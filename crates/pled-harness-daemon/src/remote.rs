//! Remote control inside the daemon: starts `pled-harness-remote`'s host, serves each device
//! session as an ordinary client connection with a remote [`ConnectionOrigin`], answers
//! the `Remote*` requests and publishes `Event::RemoteStatus`.
//!
//! A device's frames are the same NDJSON protocol a local client speaks; nothing here
//! forks the protocol handling — [`crate::connection::serve_remote`] is the local
//! connection path over a different stream. Permission prompts apply as for anyone.

use std::fmt;
use std::sync::{Arc, OnceLock};

use pled_harness_core::Core;
use pled_harness_remote::{Acceptor, HostHandle, HostOptions, PeerInfo, RemoteHost};
use pled_harness_types::{Event, RemoteConfig, Reply, validate_relay_url};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;

use crate::DaemonOptions;
use crate::connection::{ServerControl, serve_remote};

/// A paired device behind a remote connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteDevice {
    pub id: String,
    pub name: String,
}

/// Where a client connection comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionOrigin {
    /// The daemon's local socket.
    Local,
    /// A paired device through the relay.
    Remote(RemoteDevice),
}

impl ConnectionOrigin {
    pub fn is_remote(&self) -> bool {
        match self {
            Self::Local => false,
            Self::Remote(_) => true,
        }
    }
}

impl fmt::Display for ConnectionOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Local => f.write_str("local"),
            Self::Remote(device) => write!(f, "remote:{} ({})", device.name, device.id),
        }
    }
}

/// The `Remote*` requests a connection hands over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteRequest {
    Status,
    StartPairing,
    CancelPairing,
    Rename { device: String, name: String },
    Revoke { device: String },
}

/// The daemon's handle on remote control: empty until the host is up (or for good when
/// it could not start). Cheap to clone; every connection holds one in its `ServerControl`.
#[derive(Clone, Default)]
pub struct RemoteApi {
    host: Arc<OnceLock<HostHandle>>,
    /// Pinged when the host's status changes (the daemon's idle scheduler re-reads
    /// [`Self::keeps_daemon_alive`]); no timer, only the status changes themselves wake it.
    status_changed: Arc<tokio::sync::Notify>,
}

impl RemoteApi {
    /// Answers a `Remote*` request. Pairing and device changes are for the machine's own
    /// user: a paired device cannot pair another or revoke its neighbours.
    pub fn handle(&self, request: RemoteRequest, origin: &ConnectionOrigin) -> Reply {
        let Some(host) = self.host.get() else {
            return error("remote control is not available in this daemon");
        };
        if origin.is_remote() && request != RemoteRequest::Status {
            return error("a remote device cannot manage pairing or devices");
        }
        let status = |host: &HostHandle| Reply::RemoteStatus(Box::new(host.status()));
        match request {
            RemoteRequest::Status => status(host),
            RemoteRequest::StartPairing => match host.start_pairing() {
                Ok(offer) => Reply::RemotePairing(Box::new(offer)),
                Err(failure) => error(&failure.to_string()),
            },
            RemoteRequest::CancelPairing => {
                host.cancel_pairing();
                status(host)
            }
            RemoteRequest::Rename { device, name } => match host.rename_device(&device, &name) {
                Ok(()) => status(host),
                Err(failure) => error(&failure.to_string()),
            },
            RemoteRequest::Revoke { device } => match host.revoke_device(&device) {
                Ok(()) => status(host),
                Err(failure) => error(&failure.to_string()),
            },
        }
    }

    /// Applies `[remote]`. Enabled with an unusable relay URL (a hand-edited file) means
    /// off, with a warning: a plaintext `ws://` link to a foreign host is never dialled.
    pub fn apply_config(&self, config: &RemoteConfig) {
        if let Some(host) = self.host.get() {
            let (enabled, url) = effective(config);
            host.apply_settings(enabled, url);
        }
    }

    /// Whether remote control wants the daemon to stay up with no client attached: a
    /// phone cannot reach a daemon that exited for being idle.
    pub fn keeps_daemon_alive(&self) -> bool {
        self.host.get().is_some_and(|host| host.status().enabled)
    }

    /// Resolves after the next status change of the host.
    pub async fn changed(&self) {
        self.status_changed.notified().await;
    }
}

fn error(message: &str) -> Reply {
    Reply::Error {
        message: message.to_string(),
    }
}

fn effective(config: &RemoteConfig) -> (bool, &str) {
    if config.enabled
        && let Err(reason) = validate_relay_url(&config.relay_url)
    {
        log::warn!("remote.relay_url is not usable ({reason}); remote control stays off");
        return (false, &config.relay_url);
    }
    (config.enabled, &config.relay_url)
}

/// The running host and the task that forwards its status to clients.
pub struct RemoteRuntime {
    host: Option<RemoteHost>,
    events: Option<JoinHandle<()>>,
}

impl RemoteRuntime {
    pub async fn shutdown(self) {
        if let Some(events) = self.events {
            events.abort();
        }
        if let Some(host) = self.host {
            host.shutdown().await;
        }
    }
}

/// Starts the host from `[remote]`; failures (a damaged device list) leave remote
/// control unavailable and are logged, never fatal to the daemon.
pub(crate) fn start(
    opts: &DaemonOptions,
    core: Arc<Core>,
    control: ServerControl,
    admission: Arc<Semaphore>,
) -> RemoteRuntime {
    let api = control.remote.clone();
    let (enabled, relay_url) = effective(&opts.config.remote);
    let acceptor = acceptor(Arc::clone(&core), control, admission);
    let options = HostOptions {
        dir: pled_harness_remote::identity::remote_dir(&opts.paths.state_dir),
        enabled,
        relay_url: relay_url.to_string(),
    };
    let host = match RemoteHost::spawn(options, acceptor) {
        Ok(host) => host,
        Err(failure) => {
            log::error!("remote control is unavailable: {failure}");
            return RemoteRuntime {
                host: None,
                events: None,
            };
        }
    };
    let handle = host.handle();
    let _ = api.host.set(handle.clone());
    let mut changes = handle.subscribe();
    let status_changed = Arc::clone(&api.status_changed);
    let events = tokio::spawn(async move {
        while changes.changed().await.is_ok() {
            let status = changes.borrow_and_update().clone();
            core.emit_global(Event::RemoteStatus(Box::new(status)));
            status_changed.notify_one();
        }
    });
    RemoteRuntime {
        host: Some(host),
        events: Some(events),
    }
}

/// Serves a device's plaintext stream as a connection, within the daemon's connection cap.
fn acceptor(core: Arc<Core>, control: ServerControl, admission: Arc<Semaphore>) -> Acceptor {
    Arc::new(move |stream, peer: PeerInfo| {
        let core = Arc::clone(&core);
        let control = control.clone();
        let admission = Arc::clone(&admission);
        Box::pin(async move {
            let Ok(_permit) = admission.try_acquire_owned() else {
                log::warn!("daemon connection limit reached; turning remote device away");
                return;
            };
            let device = RemoteDevice {
                id: peer.device_id,
                name: peer.device_name,
            };
            serve_remote(stream, core, control, device).await;
        })
    })
}

#[cfg(test)]
#[path = "remote_tests.rs"]
mod remote_tests;
