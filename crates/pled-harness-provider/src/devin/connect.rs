//! Connect-RPC transport for Devin API using protobuf payloads.
//!
//! Protocol facts:
//! - POST `{api_server_url}/{package}.{Service}/{Method}`
//! - Headers:
//!   - `content-type: application/proto` for unary calls
//!   - `content-type: application/connect+proto` for server-streaming calls
//!   - `connect-protocol-version: 1`
//!   - `authorization: Basic {api_key}-{session_token}` (literal dash concatenation, not base64)
//! - Unary RPCs return raw protobuf bytes.
//! - Streaming RPCs use Connect 5-byte envelope framing:
//!   - Byte 0: flags (bit 0x01 = compressed, bit 0x02 = end-of-stream trailer)
//!   - Bytes 1..5: length (u32 big-endian)
//!   - Payload: protobuf bytes for data frames, JSON `{}` or error for trailer frames.

use std::collections::VecDeque;
use std::pin::Pin;
use std::time::Duration;

use futures::{Stream, StreamExt};
use serde_json::Value;

pub(crate) use super::connect_error::ConnectFailure;
use super::connect_error::read_connect_error;
pub use super::connect_error::{map_connect_error_code, parse_connect_error};
use crate::timeouts::{RESPONSE_HEADERS_TIMEOUT_SECS, StreamWaits};
use crate::{ProviderError, ResponseStage};

/// Flag bit in Connect frame header indicating the trailer/end-of-stream message.
pub const CONNECT_FLAG_END_STREAM: u8 = 0x02;

/// Connect-RPC client communicating with the Devin API server.
#[derive(Clone, Debug)]
pub struct ConnectClient {
    client: pled_harness_net::HttpClient,
    api_server_url: String,
    api_key: String,
    session_token: String,
    custom_headers: Vec<(String, String)>,
}

impl ConnectClient {
    pub fn new(
        client: pled_harness_net::HttpClient,
        api_server_url: impl Into<String>,
        api_key: impl Into<String>,
        session_token: impl Into<String>,
        custom_headers: Vec<(String, String)>,
    ) -> Self {
        Self {
            client,
            api_server_url: api_server_url.into(),
            api_key: api_key.into(),
            session_token: session_token.into(),
            custom_headers,
        }
    }

    /// Open the connection to the API server ahead of the first call.
    pub async fn prewarm(&self) {
        self.client.prewarm(&self.api_server_url).await;
    }

    pub fn api_server_url(&self) -> &str {
        &self.api_server_url
    }

    pub fn api_key(&self) -> &str {
        &self.api_key
    }

    pub fn session_token(&self) -> &str {
        &self.session_token
    }

    fn build_url(&self, method: &str) -> String {
        let path = method.strip_prefix('/').unwrap_or(method);
        format!("{}/{}", self.api_server_url.trim_end_matches('/'), path)
    }

    fn prepare_request(&self, url: &str, content_type: &str) -> reqwest::RequestBuilder {
        let mut builder = self
            .client
            .post(url)
            .header("content-type", content_type)
            .header("connect-protocol-version", "1");

        let key = self.api_key.trim();
        let token = self.session_token.trim();
        if !key.is_empty() || !token.is_empty() {
            builder = builder.header("authorization", format!("Basic {key}-{token}"));
        }

        for (k, v) in &self.custom_headers {
            builder = builder.header(k, v);
        }

        builder
    }

    /// Perform a unary Connect-RPC call sending and receiving raw protobuf bytes.
    pub async fn unary(&self, method: &str, body: &[u8]) -> Result<Vec<u8>, ProviderError> {
        self.unary_with_timeout(
            method,
            body,
            Duration::from_secs(RESPONSE_HEADERS_TIMEOUT_SECS),
        )
        .await
    }

    pub(crate) async fn unary_with_timeout(
        &self,
        method: &str,
        body: &[u8],
        timeout: Duration,
    ) -> Result<Vec<u8>, ProviderError> {
        let url = self.build_url(method);
        let req_builder = self.prepare_request(&url, "application/proto");
        let secs = timeout.as_secs().max(1);

        let mut response =
            match tokio::time::timeout(timeout, req_builder.body(body.to_vec()).send()).await {
                Ok(Ok(resp)) => resp,
                Ok(Err(e)) => {
                    crate::post::note_transport_error(&e);
                    return Err(ProviderError::Transport(e.to_string()));
                }
                Err(_) => {
                    log::warn!("connect unary {method}: no response headers within {secs}s");
                    return Err(ProviderError::NoResponse {
                        provider: String::new(),
                        stage: ResponseStage::Headers,
                        secs,
                    });
                }
            };

        let status = response.status();
        if !status.is_success() {
            let status_u16 = status.as_u16();
            return Err(read_connect_error(&mut response, status_u16, Some(timeout))
                .await
                .error);
        }

        let bytes = match tokio::time::timeout(timeout, response.bytes()).await {
            Ok(Ok(bytes)) => bytes,
            Ok(Err(e)) => return Err(ProviderError::Transport(e.to_string())),
            Err(_) => {
                log::warn!("connect unary {method}: no response body within {secs}s");
                return Err(ProviderError::NoResponse {
                    provider: String::new(),
                    stage: ResponseStage::FirstByte,
                    secs,
                });
            }
        };

        Ok(bytes.to_vec())
    }

    /// Perform a unary Connect-RPC call sending and receiving JSON payloads.
    pub async fn unary_json(
        &self,
        method: &str,
        body: &Value,
        timeout: Duration,
    ) -> Result<Value, ProviderError> {
        let url = self.build_url(method);
        let payload = serde_json::to_vec(body)
            .map_err(|e| ProviderError::Malformed(format!("connect json request {method}: {e}")))?;
        let req_builder = self
            .prepare_request(&url, "application/json")
            .header("accept", "application/json");
        let secs = timeout.as_secs().max(1);

        let mut response =
            match tokio::time::timeout(timeout, req_builder.body(payload).send()).await {
                Ok(Ok(resp)) => resp,
                Ok(Err(e)) => {
                    crate::post::note_transport_error(&e);
                    return Err(ProviderError::Transport(e.to_string()));
                }
                Err(_) => {
                    log::warn!("connect json {method}: no response headers within {secs}s");
                    return Err(ProviderError::NoResponse {
                        provider: String::new(),
                        stage: ResponseStage::Headers,
                        secs,
                    });
                }
            };

        let status = response.status();
        if !status.is_success() {
            let status_u16 = status.as_u16();
            return Err(read_connect_error(&mut response, status_u16, Some(timeout))
                .await
                .error);
        }

        let bytes = match tokio::time::timeout(
            timeout,
            pled_harness_net::read_body_capped(
                &mut response,
                pled_harness_net::MAX_JSON_BODY_BYTES,
            ),
        )
        .await
        {
            Ok(Ok(bytes)) => bytes,
            Ok(Err(e)) => return Err(ProviderError::Malformed(format!("{method} body: {e}"))),
            Err(_) => {
                log::warn!("connect json {method}: no response body within {secs}s");
                return Err(ProviderError::NoResponse {
                    provider: String::new(),
                    stage: ResponseStage::FirstByte,
                    secs,
                });
            }
        };

        serde_json::from_slice(&bytes)
            .map_err(|e| ProviderError::Malformed(format!("{method} body: {e}")))
    }

    /// Perform a server-streaming Connect-RPC call with optional idle timeout.
    pub async fn server_stream_with_idle_timeout(
        &self,
        method: &str,
        body: &[u8],
        idle_timeout: Option<(Duration, u64)>,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<Vec<u8>, ProviderError>> + Send>>, ProviderError>
    {
        let waits = idle_timeout.map(|(_, secs)| StreamWaits::from_idle(secs));
        self.server_stream(method, body, waits)
            .await
            .map_err(|failure| failure.error)
    }

    pub(crate) async fn server_stream(
        &self,
        method: &str,
        body: &[u8],
        waits: Option<StreamWaits>,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<Vec<u8>, ProviderError>> + Send>>, ConnectFailure>
    {
        let url = self.build_url(method);
        let req_builder = self.prepare_request(&url, "application/connect+proto");

        let framed_body = encode_connect_frame(0x00, body);
        let send = req_builder.body(framed_body).send();
        // Bound the wait for response headers tighter than the body idle budget
        // so a blackholed route fails promptly instead of sitting on "Thinking…".
        let response = match waits {
            Some(waits) => {
                let wait = Duration::from_secs(waits.headers_secs);
                match tokio::time::timeout(wait, send).await {
                    Ok(Ok(resp)) => resp,
                    Ok(Err(err)) => {
                        crate::post::note_transport_error(&err);
                        return Err(ConnectFailure::new(ProviderError::Transport(
                            err.to_string(),
                        )));
                    }
                    Err(_) => {
                        let secs = waits.headers_secs;
                        log::warn!("connect request: no response headers within {secs}s");
                        return Err(ConnectFailure::new(ProviderError::NoResponse {
                            provider: String::new(),
                            stage: ResponseStage::Headers,
                            secs,
                        }));
                    }
                }
            }
            None => match send.await {
                Ok(resp) => resp,
                Err(err) => {
                    crate::post::note_transport_error(&err);
                    return Err(ConnectFailure::new(ProviderError::Transport(
                        err.to_string(),
                    )));
                }
            },
        };

        let status = response.status();
        if !status.is_success() {
            let status_u16 = status.as_u16();
            let mut response = response;
            let failure = read_connect_error(
                &mut response,
                status_u16,
                waits.map(|w| Duration::from_secs(w.headers_secs)),
            )
            .await;
            return Err(failure);
        }

        Ok(decode_response_stream(response, waits))
    }
}

// ---------------------------------------------------------------------------
// Frame Encoding and Decoding
// ---------------------------------------------------------------------------

/// Encode a Connect 5-byte framed payload.
pub fn encode_connect_frame(flags: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(5 + payload.len());
    frame.push(flags);
    frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    frame.extend_from_slice(payload);
    frame
}

/// A decoded Connect frame: either data payload bytes or end-of-stream trailer.
#[derive(Debug)]
pub enum DecodedFrame {
    Data(Vec<u8>),
    End { error: Option<ProviderError> },
}

impl DecodedFrame {
    pub fn is_data(&self) -> bool {
        matches!(self, DecodedFrame::Data(_))
    }

    pub fn data(&self) -> Option<&[u8]> {
        match self {
            DecodedFrame::Data(v) => Some(v),
            DecodedFrame::End { .. } => None,
        }
    }

    pub fn is_end(&self) -> bool {
        matches!(self, DecodedFrame::End { .. })
    }

    pub fn end_error(&self) -> Option<&ProviderError> {
        match self {
            DecodedFrame::End { error } => error.as_ref(),
            DecodedFrame::Data(_) => None,
        }
    }
}

/// Incremental streaming decoder for Connect 5-byte framed streams.
#[derive(Default)]
pub struct ConnectFrameDecoder {
    buffer: Vec<u8>,
}

impl ConnectFrameDecoder {
    pub fn new() -> Self {
        Self { buffer: Vec::new() }
    }

    /// Feed byte chunks into the decoder and extract complete frames.
    pub fn feed(&mut self, chunk: &[u8]) -> Result<Vec<DecodedFrame>, ProviderError> {
        self.buffer.extend_from_slice(chunk);
        let mut frames = Vec::new();

        while self.buffer.len() >= 5 {
            let flags = self.buffer[0];
            let len = u32::from_be_bytes([
                self.buffer[1],
                self.buffer[2],
                self.buffer[3],
                self.buffer[4],
            ]) as usize;

            if self.buffer.len() < 5 + len {
                break;
            }

            let payload = self.buffer[5..5 + len].to_vec();
            self.buffer.drain(..5 + len);

            let is_end = (flags & CONNECT_FLAG_END_STREAM) != 0;
            if is_end {
                let error = if payload.is_empty() {
                    None
                } else {
                    match serde_json::from_slice::<Value>(&payload) {
                        Ok(json) => {
                            if let Some(err_obj) = json.get("error").filter(|v| !v.is_null()) {
                                Some(super::connect_error::trailer_error(err_obj))
                            } else if json.get("code").is_some() {
                                Some(super::connect_error::trailer_error(&json))
                            } else {
                                None
                            }
                        }
                        Err(e) => {
                            return Err(ProviderError::Malformed(format!(
                                "invalid Connect trailer JSON: {e}: {}",
                                crate::error_body_message(&String::from_utf8_lossy(&payload))
                            )));
                        }
                    }
                };
                frames.push(DecodedFrame::End { error });
            } else {
                frames.push(DecodedFrame::Data(payload));
            }
        }

        Ok(frames)
    }

    /// Check for incomplete leftover bytes at stream end.
    pub fn finish(&self) -> Result<(), ProviderError> {
        if !self.buffer.is_empty() {
            Err(ProviderError::Malformed(
                "incomplete Connect frame at end of stream".to_string(),
            ))
        } else {
            Ok(())
        }
    }
}

fn decode_response_stream(
    response: reqwest::Response,
    waits: Option<StreamWaits>,
) -> Pin<Box<dyn Stream<Item = Result<Vec<u8>, ProviderError>> + Send>> {
    struct StreamContext<S> {
        byte_stream: S,
        decoder: ConnectFrameDecoder,
        pending_frames: VecDeque<DecodedFrame>,
        pending_error: Option<ProviderError>,
        stream_ended: bool,
        received_any_bytes: bool,
        waits: Option<StreamWaits>,
        stall: pled_harness_net::StallWatch,
    }

    let initial = StreamContext {
        stall: pled_harness_net::StallWatch::new(&response),
        byte_stream: Box::pin(response.bytes_stream()),
        decoder: ConnectFrameDecoder::new(),
        pending_frames: VecDeque::new(),
        pending_error: None,
        stream_ended: false,
        received_any_bytes: false,
        waits,
    };

    let stream = futures::stream::unfold(initial, |mut ctx| async move {
        loop {
            if let Some(frame) = ctx.pending_frames.pop_front() {
                match frame {
                    DecodedFrame::Data(bytes) => return Some((Ok(bytes), ctx)),
                    DecodedFrame::End { error } => {
                        ctx.stream_ended = true;
                        if let Some(err) = error {
                            return Some((Err(err), ctx));
                        }
                        return None;
                    }
                }
            }

            if let Some(err) = ctx.pending_error.take() {
                ctx.stream_ended = true;
                return Some((Err(err), ctx));
            }

            if ctx.stream_ended {
                return None;
            }

            let next_item = if let Some(waits) = ctx.waits {
                let secs = if ctx.received_any_bytes {
                    waits.idle_secs
                } else {
                    waits.first_byte_secs
                };
                match tokio::time::timeout(Duration::from_secs(secs), ctx.byte_stream.next()).await
                {
                    Ok(item) => item,
                    Err(_) => {
                        ctx.stream_ended = true;
                        ctx.stall.stalled();
                        let err = if ctx.received_any_bytes {
                            ProviderError::IdleTimeout(secs)
                        } else {
                            ProviderError::NoResponse {
                                provider: String::new(),
                                stage: ResponseStage::FirstByte,
                                secs,
                            }
                        };
                        return Some((Err(err), ctx));
                    }
                }
            } else {
                ctx.byte_stream.next().await
            };

            match next_item {
                Some(Ok(bytes)) => {
                    if !bytes.is_empty() {
                        ctx.received_any_bytes = true;
                    }
                    match ctx.decoder.feed(&bytes) {
                        Ok(frames) => {
                            for frame in frames {
                                ctx.pending_frames.push_back(frame);
                            }
                        }
                        Err(err) => {
                            ctx.stream_ended = true;
                            return Some((Err(err), ctx));
                        }
                    }
                }
                Some(Err(err)) => {
                    ctx.stream_ended = true;
                    return Some((Err(ProviderError::Transport(err.to_string())), ctx));
                }
                None => {
                    ctx.stream_ended = true;
                    if let Err(err) = ctx.decoder.finish() {
                        return Some((Err(err), ctx));
                    }
                    return None;
                }
            }
        }
    });

    Box::pin(stream)
}

#[cfg(test)]
#[path = "connect_tests.rs"]
mod connect_tests;
