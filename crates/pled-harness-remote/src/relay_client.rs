//! Dialling the relay: TLS with the system roots (or plain for a loopback test relay),
//! and the backoff between attempts.

use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Error;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderValue, Request, StatusCode, header};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config,
};

use crate::error::RemoteError;
use crate::relay_wire::MAX_PAYLOAD;

pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const BACKOFF_MIN: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(60);

/// The trusted roots: the operating system's, except on Android, which has no store a
/// native-certs loader can read (Mozilla's bundled roots instead).
#[cfg(not(target_os = "android"))]
fn root_store() -> rustls::RootCertStore {
    let loaded = rustls_native_certs::load_native_certs();
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(loaded.certs);
    roots
}

#[cfg(target_os = "android")]
fn root_store() -> rustls::RootCertStore {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    roots
}

/// rustls with the trusted roots ([`root_store`]) and the workspace's ring provider.
pub fn tls_config() -> Result<Arc<rustls::ClientConfig>, RemoteError> {
    let roots = root_store();
    if roots.is_empty() {
        return Err(RemoteError::Relay("no root certificates".into()));
    }
    // `ring` is kept intentionally for static musl, Android, and Windows xwin builds without
    // aws-lc-sys's CMake/NASM toolchain.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| RemoteError::Relay(format!("TLS setup failed: {error}")))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// Opens the WebSocket to `url` (`wss://` through `tls`, `ws://` plain: loopback only,
/// which the URL validation guarantees).
pub async fn connect(
    url: &str,
    tls: &Result<Arc<rustls::ClientConfig>, RemoteError>,
) -> Result<Socket, RemoteError> {
    let connector = if url.starts_with("wss://") {
        match tls {
            Ok(config) => Connector::Rustls(Arc::clone(config)),
            Err(error) => return Err(RemoteError::Relay(error.to_string())),
        }
    } else {
        Connector::Plain
    };
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_PAYLOAD + 16))
        .max_frame_size(Some(MAX_PAYLOAD + 16));
    let request = request(url)?;
    let connecting = connect_async_tls_with_config(request, Some(config), true, Some(connector));
    match tokio::time::timeout(CONNECT_TIMEOUT, connecting).await {
        Ok(Ok((socket, _response))) => Ok(socket),
        Ok(Err(Error::Http(response))) if response.status() == StatusCode::NOT_FOUND => Err(
            RemoteError::Relay("the host is not connected to the relay".into()),
        ),
        Ok(Err(error)) => Err(RemoteError::Relay(error.to_string())),
        Err(_) => Err(RemoteError::Timeout("connecting to the relay")),
    }
}

/// The upgrade request to `url`, introducing Pled Harness to the relay by its `User-Agent`
/// (the relay tells the editions apart by it).
fn request(url: &str) -> Result<Request<()>, RemoteError> {
    let mut request = url
        .into_client_request()
        .map_err(|error| RemoteError::Relay(error.to_string()))?;
    let agent = HeaderValue::from_str(&pled_harness_types::user_agent())
        .map_err(|error| RemoteError::Relay(error.to_string()))?;
    request.headers_mut().insert(header::USER_AGENT, agent);
    Ok(request)
}

/// The wait before attempt number `attempt` (1 = the first retry): 1 s doubling to 60 s.
pub fn base_delay(attempt: u32) -> Duration {
    let doublings = attempt.saturating_sub(1).min(16);
    BACKOFF_MIN
        .saturating_mul(1u32 << doublings)
        .min(BACKOFF_MAX)
}

/// [`base_delay`] spread by up to ±20% so a relay restart does not see every host at once.
pub fn backoff(attempt: u32) -> Duration {
    jitter(base_delay(attempt))
}

/// The wait after another host took the room (close code 4002): the ceiling, so two
/// daemons sharing a key contend once a minute instead of in a tight loop.
pub fn replaced_delay() -> Duration {
    jitter(BACKOFF_MAX)
}

fn jitter(delay: Duration) -> Duration {
    delay.mul_f64(rand::random_range(0.8..1.2))
}

#[cfg(test)]
#[path = "relay_client_tests.rs"]
mod relay_client_tests;
