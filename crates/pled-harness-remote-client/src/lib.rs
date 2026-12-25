//! A [`pled_harness_client::Client`] over a remote-control link: what the Android app calls.
//!
//! [`pair`] turns a pairing code into a paired device (its identity is saved under the
//! state dir) and a connected client; [`connect`] resumes with the saved identity. Both
//! hand back the ordinary `Client` and its event receiver, so everything a local frontend
//! does with the daemon works unchanged. When the link drops, the client re-dials through
//! the relay with the saved identity on its own (`Reconnecting` / `Connected` events).

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pled_harness_client::{Client, ClientError, ClientOptions, Connector, EventReceiver};
use pled_harness_config::Paths;
pub use pled_harness_remote::RemoteError;
pub use pled_harness_remote::device::IdentityCipher;
use pled_harness_remote::device::{self, DeviceIdentity};
use pled_harness_remote::pairing::CODE_PREFIX;
pub use pled_harness_remote::pairing::PairingCode;
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream};

mod flow;
pub use flow::ReadGate;
pub mod hosts;
pub mod open_url;

/// The saved device identity (name, relay, host key, private key; mode 0600).
pub const IDENTITY_FILE: &str = "remote-device.json";

#[derive(Debug, thiserror::Error)]
pub enum RemoteClientError {
    #[error(transparent)]
    Remote(#[from] RemoteError),
    #[error(transparent)]
    Client(#[from] ClientError),
    #[error("this device is not paired: no identity at {0}")]
    NotPaired(PathBuf),
}

pub fn identity_path(state_dir: &Path) -> PathBuf {
    state_dir.join(IDENTITY_FILE)
}

/// Whether `state_dir` holds a paired identity.
pub fn is_paired(state_dir: &Path) -> Result<bool, RemoteClientError> {
    Ok(DeviceIdentity::load(&identity_path(state_dir))?.is_some())
}

/// Pairs and persists only ciphertext; accepts an already validated pairing code.
pub async fn pair_protected(
    state_dir: &Path,
    code: &PairingCode,
    device_name: &str,
    app_version: &str,
    cipher: &(impl IdentityCipher + ?Sized),
    gate: ReadGate,
) -> Result<(Client, EventReceiver), RemoteClientError> {
    let (identity, link) = device::pair(code, device_name, unix_now()).await?;
    if let Err(error) = identity.save_protected(&identity_path(state_dir), cipher) {
        link.close().await;
        return Err(error.into());
    }
    start(state_dir, identity, link, app_version, move |stream| {
        gate.wrap(stream)
    })
    .await
}

/// Resumes an encrypted identity, migrating legacy storage before any network access.
pub async fn connect_protected(
    state_dir: &Path,
    app_version: &str,
    cipher: &(impl IdentityCipher + ?Sized),
    gate: ReadGate,
) -> Result<(Client, EventReceiver), RemoteClientError> {
    let path = identity_path(state_dir);
    let identity =
        DeviceIdentity::load_protected(&path, cipher)?.ok_or(RemoteClientError::NotPaired(path))?;
    let link = device::connect(&identity).await?;
    start(state_dir, identity, link, app_version, move |stream| {
        gate.wrap(stream)
    })
    .await
}

/// Pairs with the host that issued `code`, saves the identity under `state_dir`, and
/// returns a client connected to that host's daemon. `app_version` is sent in `Hello`.
pub async fn pair(
    state_dir: &Path,
    code: &str,
    device_name: &str,
    app_version: &str,
) -> Result<(Client, EventReceiver), RemoteClientError> {
    let code = PairingCode::parse(&code_in(code)).map_err(RemoteError::from)?;
    let (identity, link) = device::pair(&code, device_name, unix_now()).await?;
    identity.save(&identity_path(state_dir))?;
    start(
        state_dir,
        identity,
        link,
        app_version,
        std::convert::identity,
    )
    .await
}

/// Resumes the saved identity (no code) and returns a connected client.
pub async fn connect(
    state_dir: &Path,
    app_version: &str,
) -> Result<(Client, EventReceiver), RemoteClientError> {
    let path = identity_path(state_dir);
    let identity = DeviceIdentity::load(&path)?.ok_or(RemoteClientError::NotPaired(path))?;
    let link = device::connect(&identity).await?;
    start(
        state_dir,
        identity,
        link,
        app_version,
        std::convert::identity,
    )
    .await
}

async fn start<S: AsyncRead + AsyncWrite + Send + Unpin + 'static>(
    state_dir: &Path,
    identity: DeviceIdentity,
    link: device::DeviceLink,
    app_version: &str,
    wrap: impl Fn(DuplexStream) -> S + Clone + Send + Sync + 'static,
) -> Result<(Client, EventReceiver), RemoteClientError> {
    // The pump ends by itself once the client drops its end of the stream, so the
    // link's handle is not kept.
    let device::DeviceLink { stream, handle: _ } = link;
    let stream = wrap(stream);
    let identity = Arc::new(identity);
    let connector = Connector::new(move || {
        let identity = Arc::clone(&identity);
        let wrap = wrap.clone();
        async move {
            device::connect(&identity)
                .await
                .map(|link| wrap(link.stream))
                .map_err(dial_error)
        }
    });
    let mut opts = ClientOptions::new(Paths::under(state_dir), app_version);
    opts.spawn_daemon = false;
    opts.replace_outdated_daemon = false;
    opts.request_timeout = std::time::Duration::from_secs(20);
    Ok(Client::connect_stream(stream, connector, opts).await?)
}

/// The pairing link inside what a user pasted: a message that carries it, a terminal line, a
/// link with a full stop after it. The scheme may come in any case (a phone keyboard
/// capitalises it); the rest is case-sensitive. Text without a link is returned as it is, for
/// the parser to refuse with its own words.
pub fn code_in(text: &str) -> String {
    let text = text.trim();
    let start = text
        .as_bytes()
        .windows(CODE_PREFIX.len())
        .position(|window| window.eq_ignore_ascii_case(CODE_PREFIX.as_bytes()));
    let Some(start) = start else {
        return text.to_owned();
    };
    // The prefix is ASCII, so `start` and the end of it are character boundaries.
    let link = text[start + CODE_PREFIX.len()..]
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .trim_end_matches(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_')));
    format!("{CODE_PREFIX}{link}")
}

/// What a failed re-dial tells the client. A host that answered and refused (the device is no
/// longer on its list) is final: `PermissionDenied` ends the client's retries with a
/// `Disconnected` carrying the reason, so the frontend can offer a new pairing. Anything else
/// (relay down, no network, the host offline) is worth another try.
fn dial_error(error: RemoteError) -> io::Error {
    let kind = if matches!(error, RemoteError::Refused(_)) {
        io::ErrorKind::PermissionDenied
    } else {
        io::ErrorKind::Other
    };
    io::Error::new(kind, error)
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod lib_tests;
