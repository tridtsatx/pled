//! Dialling the relay: TLS with the system roots (or plain for a loopback test relay),
//! and the backoff between attempts.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Error;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderValue, Request, StatusCode, header};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream, client_async_tls_with_config};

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
    connect_with_host_token(url, tls, None).await
}

/// Opens the WebSocket to `url`, attaching `X-Pled-Host-Token` when `host_token` is given.
pub async fn connect_with_host_token(
    url: &str,
    tls: &Result<Arc<rustls::ClientConfig>, RemoteError>,
    host_token: Option<&str>,
) -> Result<Socket, RemoteError> {
    let (base, query) = match url.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (url, None),
    };
    pled_harness_types::validate_relay_url(base)
        .map_err(|reason| RemoteError::Relay(format!("invalid relay URL: {reason}")))?;
    if let Some(query) = query
        && query
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '#' | '@' | '\\'))
    {
        return Err(RemoteError::Relay("invalid relay URL query".into()));
    }
    let is_wss = base.starts_with("wss://");
    let connector = if is_wss {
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
    let request = request(url, host_token)?;
    let connecting = dial(request, is_wss, config, connector);
    match tokio::time::timeout(CONNECT_TIMEOUT, connecting).await {
        Ok(result) => result,
        Err(_) => {
            pled_harness_net::note_network_error();
            Err(RemoteError::Timeout("connecting to the relay"))
        }
    }
}

/// Resolves the relay host through `pled_harness_net` (respecting encrypted DNS and
/// surfacing clear lookup failures instead of raw `getaddrinfo` errno), connects TCP
/// across the returned addresses, and runs the TLS + WebSocket handshake.
async fn dial(
    request: Request<()>,
    is_wss: bool,
    config: WebSocketConfig,
    connector: Connector,
) -> Result<Socket, RemoteError> {
    let raw_host = request
        .uri()
        .host()
        .ok_or_else(|| RemoteError::Relay("invalid relay URL: missing host".into()))?;
    let host = raw_host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(raw_host)
        .to_string();
    let port = request
        .uri()
        .port_u16()
        .unwrap_or(if is_wss { 443 } else { 80 });
    let ips = pled_harness_net::runtime::resolve_host(&host)
        .await
        .map_err(RemoteError::Relay)?;
    let mut last_err = None;
    let mut stream = None;
    for ip in ips {
        match TcpStream::connect(SocketAddr::new(ip, port)).await {
            Ok(connected) => {
                let _ = connected.set_nodelay(true);
                stream = Some(connected);
                break;
            }
            Err(err) => {
                last_err = Some(err);
            }
        }
    }
    let Some(stream) = stream else {
        pled_harness_net::note_network_error();
        let reason = last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "no addresses returned".into());
        return Err(RemoteError::Relay(format!(
            "could not connect to {host}:{port}: {reason}"
        )));
    };
    match client_async_tls_with_config(request, stream, Some(config), Some(connector)).await {
        Ok((socket, _response)) => Ok(socket),
        Err(Error::Http(response)) if response.status() == StatusCode::NOT_FOUND => Err(
            RemoteError::Relay("the host is not connected to the relay".into()),
        ),
        Err(error) => Err(RemoteError::Relay(error.to_string())),
    }
}

/// The upgrade request to `url`, introducing Pled Harness to the relay by its `User-Agent`
/// (the relay tells the editions apart by it) and optional host-ownership token.
fn request(url: &str, host_token: Option<&str>) -> Result<Request<()>, RemoteError> {
    let mut request = url
        .into_client_request()
        .map_err(|error| RemoteError::Relay(error.to_string()))?;
    let agent = HeaderValue::from_str(&pled_harness_types::user_agent())
        .map_err(|error| RemoteError::Relay(error.to_string()))?;
    request.headers_mut().insert(header::USER_AGENT, agent);
    if let Some(token) = host_token {
        let value = HeaderValue::from_str(token)
            .map_err(|_| RemoteError::Relay("invalid host auth token".into()))?;
        request
            .headers_mut()
            .insert(crate::keys::HOST_TOKEN_HEADER, value);
    }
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
