//! Speech-to-text contracts, audio/multipart helpers, and real-time WebSocket clients.

pub mod audio;
pub(crate) mod deepgram_realtime;
pub(crate) mod elevenlabs_realtime;
pub(crate) mod multipart;
pub(crate) mod openai;
pub(crate) mod openai_realtime;

use std::time::Duration;

use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::handshake::client::Request as WsRequest;
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};

use crate::ProviderError;

const WS_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
pub(crate) const WS_FINISH_TIMEOUT: Duration = Duration::from_secs(15);
pub(crate) const STT_STREAM_CHANNEL_CAP: usize = 64;

/// A batch speech-to-text request containing mono signed 16-bit PCM audio.
#[derive(Clone, Debug)]
pub struct SttRequest {
    pub model: String,
    pub pcm16: Vec<u8>,
    pub sample_rate: u32,
    pub language: Option<String>,
    pub prompt: Option<String>,
}

/// Events emitted by a real-time STT WebSocket session.
///
/// `Partial` carries the full running transcript so far (committed + interim) so
/// consumers replace their draft span without provider-specific concatenation.
/// `Final` carries the complete final transcript once on completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SttStreamEvent {
    Partial(String),
    Final(String),
    Error(String),
}

/// Commands pushed into a live STT WebSocket session.
#[derive(Clone, Debug)]
pub enum SttStreamInput {
    Chunk(Vec<u8>),
    Finish,
    Cancel,
}

/// Bidirectional handle to an active real-time STT stream.
pub struct SttSession {
    pub input: mpsc::Sender<SttStreamInput>,
    pub events: mpsc::Receiver<SttStreamEvent>,
}

/// Join non-empty committed text and current interim hypothesis with a single space.
pub(crate) fn join_transcript(committed: &str, interim: &str) -> String {
    let c = committed.trim();
    let i = interim.trim();
    match (c.is_empty(), i.is_empty()) {
        (true, true) => String::new(),
        (false, true) => c.to_string(),
        (true, false) => i.to_string(),
        (false, false) => format!("{c} {i}"),
    }
}

/// Convert an `http://` or `https://` base URL into `ws://` or `wss://`.
pub(crate) fn http_to_ws_url(raw: &str) -> Result<url::Url, ProviderError> {
    let mut parsed = url::Url::parse(raw.trim())
        .map_err(|err| ProviderError::Config(format!("invalid STT URL '{raw}': {err}")))?;
    match parsed.scheme() {
        "http" => {
            let _ = parsed.set_scheme("ws");
        }
        "https" => {
            let _ = parsed.set_scheme("wss");
        }
        "ws" | "wss" => {}
        other => {
            return Err(ProviderError::Config(format!(
                "unsupported STT URL scheme '{other}'"
            )));
        }
    }
    Ok(parsed)
}

/// Open an outbound WebSocket using the process-wide rustls roots (HTTP/1.1 ALPN).
pub(crate) async fn connect_ws(
    request: WsRequest,
) -> Result<WebSocketStream<MaybeTlsStream<TcpStream>>, ProviderError> {
    let connector = pled_harness_net::ws_tls_config()
        .ok()
        .map(Connector::Rustls);
    let fut = tokio_tungstenite::connect_async_tls_with_config(request, None, false, connector);
    match tokio::time::timeout(WS_CONNECT_TIMEOUT, fut).await {
        Ok(Ok((stream, _))) => Ok(stream),
        Ok(Err(err)) => Err(ProviderError::Transport(format!(
            "WebSocket connect failed: {err}"
        ))),
        Err(_) => Err(ProviderError::Transport(format!(
            "WebSocket connect timed out after {}s",
            WS_CONNECT_TIMEOUT.as_secs()
        ))),
    }
}

#[cfg(test)]
#[path = "stt_tests.rs"]
mod stt_tests;
