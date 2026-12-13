//! Parsing and rewriting the head of the one request a proxy connection carries.

/// Longest request head accepted.
pub(crate) const MAX_HEAD_BYTES: usize = 16 * 1024;

/// What the client asked the proxy to do.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// `CONNECT host:port`: a tunnel.
    Tunnel { host: String, port: u16 },
    /// `GET http://host[:port]/path ...`: forward this one request, then relay.
    Forward {
        host: String,
        port: u16,
        /// The request line's method and origin-form target.
        method: String,
        path: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Head {
    pub target: Target,
    /// Header lines to forward (already without hop-by-hop headers and `Host`).
    pub headers: Vec<String>,
}

/// Index just past the blank line that ends the head.
pub(crate) fn head_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

pub(crate) fn parse_head(raw: &[u8]) -> Result<Head, &'static str> {
    let text = std::str::from_utf8(raw).map_err(|_| "request head is not UTF-8")?;
    let mut lines = text.split("\r\n");
    let request_line = lines.next().ok_or("empty request")?;
    let mut parts = request_line.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err("malformed request line");
    };
    if !version.starts_with("HTTP/1.") {
        return Err("only HTTP/1.x is supported");
    }
    let headers = lines
        .take_while(|line| !line.is_empty())
        .filter(|line| !is_dropped(line))
        .map(str::to_owned)
        .collect();

    let target = if method.eq_ignore_ascii_case("CONNECT") {
        let (host, port) = split_authority(target, 443).ok_or("bad CONNECT authority")?;
        Target::Tunnel { host, port }
    } else {
        let url = url::Url::parse(target).map_err(|_| "proxy requests need an absolute URL")?;
        if url.scheme() != "http" {
            return Err("only http:// URLs are forwarded; use CONNECT for https");
        }
        let host = url
            .host_str()
            .ok_or("URL without a host")?
            .trim_matches(|c| c == '[' || c == ']')
            .to_owned();
        let port = url.port_or_known_default().unwrap_or(80);
        let mut path = url.path().to_owned();
        if let Some(query) = url.query() {
            path.push('?');
            path.push_str(query);
        }
        Target::Forward {
            host,
            port,
            method: method.to_owned(),
            path,
        }
    };
    Ok(Head { target, headers })
}

/// The bytes to send upstream for a [`Target::Forward`]: origin-form request
/// line, `Host` set from the URL (not the client), one request per connection.
pub(crate) fn forward_bytes(head: &Head) -> Option<Vec<u8>> {
    let Target::Forward {
        host,
        port,
        method,
        path,
    } = &head.target
    else {
        return None;
    };
    let authority = if host.contains(':') {
        format!("[{host}]:{port}")
    } else if *port == 80 {
        host.clone()
    } else {
        format!("{host}:{port}")
    };
    let mut out = format!("{method} {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n");
    for line in &head.headers {
        out.push_str(line);
        out.push_str("\r\n");
    }
    out.push_str("\r\n");
    Some(out.into_bytes())
}

/// Hop-by-hop and routing headers the proxy replaces or removes.
fn is_dropped(line: &str) -> bool {
    let name = line.split(':').next().unwrap_or("").trim();
    [
        "host",
        "connection",
        "proxy-connection",
        "proxy-authorization",
        "keep-alive",
    ]
    .iter()
    .any(|dropped| name.eq_ignore_ascii_case(dropped))
}

/// `host:port` or `[v6]:port`; the port defaults to `default_port` only when absent.
fn split_authority(authority: &str, default_port: u16) -> Option<(String, u16)> {
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        let port = match tail {
            "" => default_port,
            tail => tail.strip_prefix(':')?.parse().ok()?,
        };
        (host, port)
    } else {
        match authority.split_once(':') {
            None => (authority, default_port),
            Some((host, port)) if !port.contains(':') => (host, port.parse().ok()?),
            Some(_) => return None,
        }
    };
    (!host.is_empty()).then(|| (host.to_owned(), port))
}
