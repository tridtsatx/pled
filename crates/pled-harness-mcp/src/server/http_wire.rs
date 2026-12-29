//! Pure-Rust HTTP/1.1 request parsing, response framing, SSE writer, and security checks.

use std::io;
use std::time::Duration;

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::types::MAX_LINE_BYTES;

/// Maximum total size of an HTTP/1.1 request line plus all headers (16 KiB).
pub const MAX_HTTP_HEADER_BYTES: usize = 16 * 1024;
/// Maximum number of HTTP/1.1 headers accepted on one request.
pub const MAX_HTTP_HEADERS: usize = 64;
/// Maximum decoded HTTP/1.1 request body size (matches stdio [`MAX_LINE_BYTES`], 8 MiB).
pub const MAX_HTTP_BODY_BYTES: usize = MAX_LINE_BYTES;
/// Maximum time allowed to finish reading request headers after the first byte arrives.
pub(crate) const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Maximum time allowed to receive a request body once headers are complete.
pub(crate) const BODY_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Parsed HTTP/1.1 request with lowercased header names.
pub(crate) struct HttpRequest {
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) version_minor: u8,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
}

impl HttpRequest {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        let target = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(k, _)| *k == target)
            .map(|(_, v)| v.as_str())
    }

    pub(crate) fn headers_contain_token(&self, name: &str, token: &str) -> bool {
        let target = name.to_ascii_lowercase();
        self.headers.iter().any(|(k, v)| {
            *k == target
                && v.split(',')
                    .any(|part| part.trim().eq_ignore_ascii_case(token))
        })
    }

    pub(crate) fn wants_sse(&self) -> bool {
        self.headers.iter().any(|(k, v)| {
            k == "accept"
                && v.split(',').any(|part| {
                    part.split(';')
                        .next()
                        .is_some_and(|media| media.trim().eq_ignore_ascii_case("text/event-stream"))
                })
        })
    }

    pub(crate) fn is_json_content_type(&self) -> bool {
        self.header("content-type").is_some_and(|v| {
            v.split(';')
                .next()
                .is_some_and(|media| media.trim().eq_ignore_ascii_case("application/json"))
        })
    }

    pub(crate) fn keep_alive(&self) -> bool {
        if self.headers_contain_token("connection", "close") {
            return false;
        }
        if self.version_minor >= 1 {
            true
        } else {
            self.headers_contain_token("connection", "keep-alive")
        }
    }
}

/// Errors encountered while reading one HTTP/1.1 request from a socket.
pub(crate) enum HttpReadError {
    Closed,
    IdleTimeout,
    HeaderTimeout,
    HeadersTooLarge,
    TooManyHeaders,
    BodyTooLarge,
    BadRequest(&'static str),
    Io(io::Error),
}

/// Reads a single HTTP/1.1 request, enforcing header, count, timeout, and body caps.
pub(crate) async fn read_http_request<R>(
    reader: &mut R,
    idle_timeout: Duration,
) -> Result<HttpRequest, HttpReadError>
where
    R: AsyncBufRead + Unpin,
{
    let mut header_bytes = 0usize;
    let first_line = match tokio::time::timeout(idle_timeout, reader.fill_buf()).await {
        Err(_) => return Err(HttpReadError::IdleTimeout),
        Ok(Err(err)) => return Err(HttpReadError::Io(err)),
        Ok(Ok([])) => return Err(HttpReadError::Closed),
        Ok(Ok(_)) => read_header_line_timed(reader, &mut header_bytes, HEADER_READ_TIMEOUT).await?,
    };

    let (method, path, version_minor) = parse_request_line(&first_line)?;

    let mut headers = Vec::new();
    let deadline = tokio::time::Instant::now() + HEADER_READ_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(HttpReadError::HeaderTimeout);
        }
        let line = read_header_line_timed(reader, &mut header_bytes, remaining).await?;
        if line.is_empty() {
            break;
        }
        if headers.len() >= MAX_HTTP_HEADERS {
            return Err(HttpReadError::TooManyHeaders);
        }
        let (name, value) = line
            .split_once(':')
            .ok_or(HttpReadError::BadRequest("malformed header line"))?;
        let trimmed_name = name.trim();
        if trimmed_name.is_empty() || trimmed_name.bytes().any(|b| b.is_ascii_whitespace()) {
            return Err(HttpReadError::BadRequest("invalid header name"));
        }
        headers.push((trimmed_name.to_ascii_lowercase(), value.trim().to_string()));
    }

    let body = tokio::time::timeout(BODY_READ_TIMEOUT, read_body(reader, &headers))
        .await
        .map_err(|_| HttpReadError::BadRequest("body read timed out"))??;

    Ok(HttpRequest {
        method,
        path,
        version_minor,
        headers,
        body,
    })
}

async fn read_header_line_timed<R>(
    reader: &mut R,
    total_bytes: &mut usize,
    timeout: Duration,
) -> Result<String, HttpReadError>
where
    R: AsyncBufRead + Unpin,
{
    tokio::time::timeout(
        timeout,
        read_capped_crlf_line(reader, total_bytes, MAX_HTTP_HEADER_BYTES),
    )
    .await
    .map_err(|_| HttpReadError::HeaderTimeout)?
}

async fn read_capped_crlf_line<R>(
    reader: &mut R,
    total_bytes: &mut usize,
    max_total: usize,
) -> Result<String, HttpReadError>
where
    R: AsyncBufRead + Unpin,
{
    let mut line = Vec::new();
    loop {
        let (consumed, done) = {
            let available = reader.fill_buf().await.map_err(HttpReadError::Io)?;
            if available.is_empty() {
                return Err(HttpReadError::Closed);
            }
            if let Some(pos) = available.iter().position(|&b| b == b'\n') {
                let take = pos + 1;
                *total_bytes = total_bytes.saturating_add(take);
                if *total_bytes > max_total {
                    return Err(HttpReadError::HeadersTooLarge);
                }
                line.extend_from_slice(&available[..take]);
                (take, true)
            } else {
                let take = available.len();
                *total_bytes = total_bytes.saturating_add(take);
                if *total_bytes > max_total {
                    return Err(HttpReadError::HeadersTooLarge);
                }
                line.extend_from_slice(available);
                (take, false)
            }
        };
        reader.consume(consumed);
        if done {
            break;
        }
    }
    if line.ends_with(b"\n") {
        line.pop();
    }
    if line.ends_with(b"\r") {
        line.pop();
    }
    String::from_utf8(line).map_err(|_| HttpReadError::BadRequest("invalid UTF-8 in headers"))
}

fn parse_request_line(line: &str) -> Result<(String, String, u8), HttpReadError> {
    let mut parts = line.split_whitespace();
    let method = parts
        .next()
        .ok_or(HttpReadError::BadRequest("missing HTTP method"))?;
    let target = parts
        .next()
        .ok_or(HttpReadError::BadRequest("missing request target"))?;
    let version = parts
        .next()
        .ok_or(HttpReadError::BadRequest("missing HTTP version"))?;
    if parts.next().is_some() {
        return Err(HttpReadError::BadRequest(
            "unexpected token in request line",
        ));
    }
    let minor = match version {
        "HTTP/1.1" => 1,
        "HTTP/1.0" => 0,
        _ => return Err(HttpReadError::BadRequest("unsupported HTTP version")),
    };
    let path = target.split('?').next().unwrap_or(target);
    Ok((method.to_string(), path.to_string(), minor))
}

async fn read_body<R>(
    reader: &mut R,
    headers: &[(String, String)],
) -> Result<Vec<u8>, HttpReadError>
where
    R: AsyncBufRead + Unpin,
{
    let is_chunked = headers.iter().any(|(k, v)| {
        k == "transfer-encoding"
            && v.split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("chunked"))
    });
    if is_chunked {
        return read_chunked_body(reader).await;
    }

    let mut content_length: Option<usize> = None;
    for (k, v) in headers {
        if k == "content-length" {
            let parsed = v
                .parse::<usize>()
                .map_err(|_| HttpReadError::BadRequest("invalid Content-Length"))?;
            if let Some(prev) = content_length
                && prev != parsed
            {
                return Err(HttpReadError::BadRequest("conflicting Content-Length"));
            }
            content_length = Some(parsed);
        }
    }

    let Some(len) = content_length else {
        return Ok(Vec::new());
    };
    if len > MAX_HTTP_BODY_BYTES {
        return Err(HttpReadError::BodyTooLarge);
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body).await.map_err(|err| {
        if err.kind() == io::ErrorKind::UnexpectedEof {
            HttpReadError::Closed
        } else {
            HttpReadError::Io(err)
        }
    })?;
    Ok(body)
}

async fn read_chunked_body<R>(reader: &mut R) -> Result<Vec<u8>, HttpReadError>
where
    R: AsyncBufRead + Unpin,
{
    let mut body = Vec::new();
    let mut meta_bytes = 0usize;
    loop {
        let size_line =
            read_capped_crlf_line(reader, &mut meta_bytes, MAX_HTTP_HEADER_BYTES).await?;
        let hex = size_line.split(';').next().unwrap_or("").trim();
        let chunk_len = usize::from_str_radix(hex, 16)
            .map_err(|_| HttpReadError::BadRequest("invalid chunk size"))?;
        if chunk_len == 0 {
            loop {
                let trailer =
                    read_capped_crlf_line(reader, &mut meta_bytes, MAX_HTTP_HEADER_BYTES).await?;
                if trailer.is_empty() {
                    break;
                }
            }
            return Ok(body);
        }
        let next_total = body.len().saturating_add(chunk_len);
        if next_total > MAX_HTTP_BODY_BYTES {
            return Err(HttpReadError::BodyTooLarge);
        }
        let start = body.len();
        body.resize(next_total, 0);
        reader.read_exact(&mut body[start..]).await.map_err(|err| {
            if err.kind() == io::ErrorKind::UnexpectedEof {
                HttpReadError::Closed
            } else {
                HttpReadError::Io(err)
            }
        })?;
        let mut crlf = [0u8; 2];
        reader
            .read_exact(&mut crlf)
            .await
            .map_err(HttpReadError::Io)?;
        if &crlf != b"\r\n" {
            return Err(HttpReadError::BadRequest("missing CRLF after chunk"));
        }
    }
}

/// Writes an HTTP/1.1 JSON response with explicit `Content-Length`.
pub(crate) async fn write_json_response<W>(
    writer: &mut W,
    status: &str,
    body: &[u8],
    extra_headers: &[(&str, &str)],
    keep_alive: bool,
) -> io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    let conn = if keep_alive { "keep-alive" } else { "close" };
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: {conn}\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    writer.write_all(head.as_bytes()).await?;
    writer.write_all(body).await?;
    writer.flush().await
}

/// Writes an HTTP/1.1 empty response (`202`, `204`, `401`, `403`, `404`, `405`, `413`, `415`).
pub(crate) async fn write_empty_response<W>(
    writer: &mut W,
    status: &str,
    extra_headers: &[(&str, &str)],
    keep_alive: bool,
) -> io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    let conn = if keep_alive { "keep-alive" } else { "close" };
    let mut head = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: {conn}\r\n");
    for (k, v) in extra_headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    writer.write_all(head.as_bytes()).await?;
    writer.flush().await
}

/// Chunked HTTP/1.1 Server-Sent Events writer used for active `tools/call` responses.
pub(crate) struct SseWriter<'a, W> {
    writer: &'a mut W,
}

impl<'a, W> SseWriter<'a, W>
where
    W: AsyncWrite + Unpin,
{
    pub(crate) async fn start(
        writer: &'a mut W,
        extra_headers: &[(&str, &str)],
        keep_alive: bool,
    ) -> io::Result<Self> {
        let conn = if keep_alive { "keep-alive" } else { "close" };
        let mut head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nTransfer-Encoding: chunked\r\nConnection: {conn}\r\n"
        );
        for (k, v) in extra_headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str("\r\n");
        writer.write_all(head.as_bytes()).await?;
        writer.flush().await?;
        Ok(Self { writer })
    }

    pub(crate) async fn write_comment(&mut self, comment: &str) -> io::Result<()> {
        let payload = format!(": {comment}\n\n");
        self.write_chunk(payload.as_bytes()).await
    }

    pub(crate) async fn write_event(&mut self, event: &str, data: &[u8]) -> io::Result<()> {
        let mut payload = Vec::with_capacity(event.len() + data.len() + 18);
        payload.extend_from_slice(b"event: ");
        payload.extend_from_slice(event.as_bytes());
        payload.extend_from_slice(b"\ndata: ");
        payload.extend_from_slice(data);
        payload.extend_from_slice(b"\n\n");
        self.write_chunk(&payload).await
    }

    pub(crate) async fn finish(self) -> io::Result<()> {
        self.writer.write_all(b"0\r\n\r\n").await?;
        self.writer.flush().await
    }

    async fn write_chunk(&mut self, data: &[u8]) -> io::Result<()> {
        let prefix = format!("{:x}\r\n", data.len());
        self.writer.write_all(prefix.as_bytes()).await?;
        self.writer.write_all(data).await?;
        self.writer.write_all(b"\r\n").await?;
        self.writer.flush().await
    }
}

/// Accepts only loopback `Host` headers targeting our exact bound port.
pub(crate) fn is_allowed_loopback_host(host: &str, bound_port: u16) -> bool {
    let h = host.trim();
    if let Some(port_str) = h.strip_prefix("127.0.0.1:") {
        return port_str.parse::<u16>().ok() == Some(bound_port);
    }
    if let Some(port_str) = h.strip_prefix("[::1]:") {
        return port_str.parse::<u16>().ok() == Some(bound_port);
    }
    if let Some((name, port_str)) = h.rsplit_once(':')
        && name.eq_ignore_ascii_case("localhost")
    {
        return port_str.parse::<u16>().ok() == Some(bound_port);
    }
    false
}

/// Allows absent `Origin` (non-browser CLI clients) or loopback origins only.
pub(crate) fn is_allowed_origin(origin: Option<&str>) -> bool {
    let Some(raw) = origin else {
        return true;
    };
    let trimmed = raw.trim();
    let rest = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"));
    let Some(authority_and_path) = rest else {
        return false;
    };
    let authority = authority_and_path
        .split('/')
        .next()
        .unwrap_or(authority_and_path);
    if authority == "127.0.0.1"
        || authority == "[::1]"
        || authority.eq_ignore_ascii_case("localhost")
    {
        return true;
    }
    if let Some(port) = authority.strip_prefix("127.0.0.1:") {
        return port.parse::<u16>().is_ok();
    }
    if let Some(port) = authority.strip_prefix("[::1]:") {
        return port.parse::<u16>().is_ok();
    }
    if let Some((host, port)) = authority.rsplit_once(':')
        && host.eq_ignore_ascii_case("localhost")
    {
        return port.parse::<u16>().is_ok();
    }
    false
}

/// Extracts the token from an `Authorization: Bearer <token>` header.
pub(crate) fn extract_bearer_token(header: &str) -> Option<&str> {
    let trimmed = header.trim();
    let (scheme, rest) = trimmed.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = rest.trim();
    (!token.is_empty()).then_some(token)
}

/// Constant-time byte-slice equality check for bearer tokens.
pub(crate) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    let max_len = a.len().max(b.len());
    let mut diff = a.len() ^ b.len();
    for i in 0..max_len {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= (x ^ y) as usize;
    }
    diff == 0
}
