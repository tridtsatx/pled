//! The host side of remote control: [`RemoteHost`] owns the relay link and the device
//! sessions; the daemon holds a [`HostHandle`] for status, pairing and device changes.
//!
//! Off, the host is one task parked on its settings channel: no socket, no timer.

use std::path::PathBuf;
use std::sync::Arc;

use pled_harness_types::{RemoteLinkState, RemotePairing, RemoteStatus};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::error::RemoteError;
use crate::keys::{b64, room_id_hex};
use crate::pairing::PairingBook;
use crate::shared::{Settings, Shared, unix_now};
use crate::slot::Acceptor;

/// What the daemon passes in: where the host keeps its files and how to run it.
pub struct HostOptions {
    /// The directory of the host key and the device list (see [`crate::identity::remote_dir`]).
    pub dir: PathBuf,
    pub enabled: bool,
    pub relay_url: String,
}

/// A running host. Dropping it leaves the task running; call [`RemoteHost::shutdown`].
pub struct RemoteHost {
    handle: HostHandle,
    task: JoinHandle<()>,
}

/// A cheap handle to the host: status, pairing, devices, settings.
#[derive(Clone)]
pub struct HostHandle {
    shared: Arc<Shared>,
}

impl RemoteHost {
    /// Starts the host; `acceptor` is called with each established device session.
    pub fn spawn(options: HostOptions, acceptor: Acceptor) -> Result<Self, RemoteError> {
        let shared = Shared::new(
            options.dir,
            Settings {
                enabled: options.enabled,
                relay_url: options.relay_url,
            },
        )?;
        let task = tokio::spawn(run(Arc::clone(&shared), acceptor));
        Ok(Self {
            handle: HostHandle { shared },
            task,
        })
    }

    pub fn handle(&self) -> HostHandle {
        self.handle.clone()
    }

    /// Ends every session and the link, then waits for the task.
    pub async fn shutdown(self) {
        self.handle.shared.shutdown.cancel();
        self.handle.shared.set_expiry_task(None);
        let _ = self.task.await;
    }
}

async fn run(shared: Arc<Shared>, acceptor: Acceptor) {
    let mut settings_rx = shared.settings.subscribe();
    loop {
        let settings = settings_rx.borrow_and_update().clone();
        if shared.shutdown.is_cancelled() {
            return;
        }
        if settings.enabled {
            match shared.identity() {
                Ok(host) => {
                    crate::link::run(&shared, host, &acceptor, &mut settings_rx).await;
                    shared.cancel_all_sessions();
                    if shared.shutdown.is_cancelled() {
                        shared.set_link(RemoteLinkState::Off, None);
                        return;
                    }
                    continue;
                }
                Err(error) => {
                    log::error!("remote: no host key: {error}");
                    shared.set_link(RemoteLinkState::Off, Some(error.to_string()));
                }
            }
        } else {
            shared.set_link(RemoteLinkState::Off, None);
        }
        tokio::select! {
            changed = settings_rx.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            () = shared.shutdown.cancelled() => return,
        }
    }
}

impl HostHandle {
    /// Applies `remote.enabled` / `remote.relay_url`; a no-op when nothing changed.
    pub fn apply_settings(&self, enabled: bool, relay_url: &str) {
        let next = Settings {
            enabled,
            relay_url: relay_url.to_string(),
        };
        let changed = self.shared.settings.send_if_modified(|current| {
            if *current == next {
                false
            } else {
                *current = next;
                true
            }
        });
        if changed {
            // `serve` notices the change and returns; the status follows its link state.
            self.shared.publish();
        }
    }

    pub fn status(&self) -> RemoteStatus {
        self.shared.status()
    }

    pub fn subscribe(&self) -> watch::Receiver<RemoteStatus> {
        self.shared.subscribe()
    }

    /// Opens a pairing offer (replacing an open one); needs remote control on.
    pub fn start_pairing(&self) -> Result<RemotePairing, RemoteError> {
        self.start_pairing_at(unix_now())
    }

    /// [`start_pairing`](Self::start_pairing) with the clock given: tests open an offer
    /// that is already stale to see the host refuse it.
    pub fn start_pairing_at(&self, now: i64) -> Result<RemotePairing, RemoteError> {
        let settings = self.shared.settings.borrow().clone();
        if !settings.enabled {
            return Err(RemoteError::Invalid(
                "remote control is off; turn on remote.enabled first".into(),
            ));
        }
        let host = self.shared.identity()?;
        let code = self
            .shared
            .with_pairing(|book| book.open(now, &settings.relay_url, host.public()))?;
        self.arm_expiry(code.expires_at - unix_now());
        self.shared.publish();
        Ok(RemotePairing {
            relay_url: code.relay_url.clone(),
            room_id: room_id_hex(host.public()),
            host_key: b64(host.public()),
            secret: b64(&*code.secret),
            expires_at: code.expires_at,
            code: code.encode(),
        })
    }

    /// Withdraws the open pairing offer.
    pub fn cancel_pairing(&self) {
        self.shared.with_pairing(PairingBook::cancel);
        self.shared.set_expiry_task(None);
        self.shared.publish();
    }

    pub fn rename_device(&self, id: &str, name: &str) -> Result<(), RemoteError> {
        let found = self
            .shared
            .with_devices(|devices| devices.rename(id, name))?;
        self.shared.publish();
        if found {
            Ok(())
        } else {
            Err(RemoteError::Invalid(format!("no paired device {id}")))
        }
    }

    /// Forgets a device and ends its session now.
    pub fn revoke_device(&self, id: &str) -> Result<(), RemoteError> {
        let removed = self.shared.with_devices(|devices| devices.revoke(id))?;
        if removed.is_none() {
            return Err(RemoteError::Invalid(format!("no paired device {id}")));
        }
        self.shared.cancel_device(id);
        self.shared.publish();
        Ok(())
    }

    /// One task that wakes at the offer's expiry to withdraw it and tell subscribers;
    /// replaced or aborted with the offer.
    fn arm_expiry(&self, seconds: i64) {
        let shared = Arc::clone(&self.shared);
        let wait = std::time::Duration::from_secs(u64::try_from(seconds).unwrap_or(0));
        let task = tokio::spawn(async move {
            tokio::select! {
                () = tokio::time::sleep(wait) => shared.publish(),
                () = shared.shutdown.cancelled() => {}
            }
        });
        self.shared.set_expiry_task(Some(task.abort_handle()));
    }
}
