//! The host's state shared by the settings loop, the relay link, the device sessions and
//! the handle the daemon holds. Every lock is taken alone and briefly, never across an
//! `.await`, and never inside another: a status is assembled by reading them one by one.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use pled_harness_types::{RemoteLinkState, RemoteStatus};
use tokio::sync::watch;
use tokio::task::AbortHandle;
use tokio_util::sync::CancellationToken;

use crate::devices::DeviceStore;
use crate::error::RemoteError;
use crate::identity;
use crate::keys::{KeyPair, room_id_hex};
use crate::pairing::PairingBook;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Settings {
    pub enabled: bool,
    pub relay_url: String,
}

pub(crate) struct SessionEntry {
    /// Tells a session apart from an earlier one that used the same slot number.
    pub generation: u64,
    /// The device it belongs to, once the handshake named it.
    pub device: Option<String>,
    pub cancel: CancellationToken,
}

#[derive(Clone, Default)]
struct Link {
    state: RemoteLinkState,
    detail: Option<String>,
}

pub(crate) struct Shared {
    dir: PathBuf,
    pub settings: watch::Sender<Settings>,
    identity: Mutex<Option<Arc<KeyPair>>>,
    devices: Mutex<DeviceStore>,
    pairing: Mutex<PairingBook>,
    expiry: Mutex<Option<AbortHandle>>,
    sessions: Mutex<HashMap<u8, SessionEntry>>,
    generations: AtomicU64,
    link: Mutex<Link>,
    status: watch::Sender<RemoteStatus>,
    pub shutdown: CancellationToken,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

impl Shared {
    pub(crate) fn new(dir: PathBuf, settings: Settings) -> Result<Arc<Self>, RemoteError> {
        let devices = DeviceStore::load(&dir)?;
        let identity = identity::load_existing(&dir)?.map(Arc::new);
        let (settings_tx, _) = watch::channel(settings);
        let (status_tx, _) = watch::channel(RemoteStatus::default());
        let shared = Arc::new(Self {
            dir,
            settings: settings_tx,
            identity: Mutex::new(identity),
            devices: Mutex::new(devices),
            pairing: Mutex::new(PairingBook::default()),
            expiry: Mutex::new(None),
            sessions: Mutex::new(HashMap::new()),
            generations: AtomicU64::new(0),
            link: Mutex::new(Link::default()),
            status: status_tx,
            shutdown: CancellationToken::new(),
        });
        shared.publish();
        Ok(shared)
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<RemoteStatus> {
        self.status.subscribe()
    }

    pub(crate) fn status(&self) -> RemoteStatus {
        self.status.borrow().clone()
    }

    /// The host key, created and saved on first use.
    pub(crate) fn identity(&self) -> Result<Arc<KeyPair>, RemoteError> {
        let mut slot = lock(&self.identity);
        if let Some(key) = slot.as_ref() {
            return Ok(Arc::clone(key));
        }
        let key = Arc::new(identity::load_or_create(&self.dir)?);
        *slot = Some(Arc::clone(&key));
        Ok(key)
    }

    /// Rebuilds the status and wakes its subscribers when it changed.
    pub(crate) fn publish(&self) {
        let settings = self.settings.borrow().clone();
        let link = lock(&self.link).clone();
        let room_id = lock(&self.identity)
            .as_ref()
            .map(|key| room_id_hex(key.public()));
        let connected: HashSet<String> = lock(&self.sessions)
            .values()
            .filter_map(|session| session.device.clone())
            .collect();
        let devices = lock(&self.devices)
            .devices()
            .iter()
            .map(|device| device.info(connected.contains(&device.id())))
            .collect();
        let pairing_expires_at = lock(&self.pairing).expires_at(unix_now());
        let status = RemoteStatus {
            enabled: settings.enabled,
            link: link.state,
            relay_url: settings.relay_url,
            room_id,
            detail: link.detail,
            devices,
            pairing_expires_at,
        };
        self.status.send_if_modified(|current| {
            if *current == status {
                false
            } else {
                *current = status;
                true
            }
        });
    }

    pub(crate) fn set_link(&self, state: RemoteLinkState, detail: Option<String>) {
        *lock(&self.link) = Link { state, detail };
        self.publish();
    }

    pub(crate) fn with_devices<T>(&self, f: impl FnOnce(&mut DeviceStore) -> T) -> T {
        f(&mut lock(&self.devices))
    }

    pub(crate) fn with_pairing<T>(&self, f: impl FnOnce(&mut PairingBook) -> T) -> T {
        f(&mut lock(&self.pairing))
    }

    /// Remembers the task that withdraws the open offer at its expiry; aborts the old one.
    pub(crate) fn set_expiry_task(&self, task: Option<AbortHandle>) {
        if let Some(old) = std::mem::replace(&mut *lock(&self.expiry), task) {
            old.abort();
        }
    }

    // ----- sessions -----

    /// Room for one more session (`cap` is the relay's device limit from its `HELLO`):
    /// registers `slot` and returns its generation; `None` when the host is full.
    pub(crate) fn register_session(
        &self,
        slot: u8,
        cancel: CancellationToken,
        cap: usize,
    ) -> Option<u64> {
        let mut sessions = lock(&self.sessions);
        if sessions.len() >= cap && !sessions.contains_key(&slot) {
            return None;
        }
        let generation = self.generations.fetch_add(1, Ordering::Relaxed);
        let entry = SessionEntry {
            generation,
            device: None,
            cancel,
        };
        if let Some(old) = sessions.insert(slot, entry) {
            old.cancel.cancel();
        }
        Some(generation)
    }

    /// Names the device of `slot`'s session; `false` when it was revoked meanwhile.
    pub(crate) fn bind_device(&self, slot: u8, device: &str) -> bool {
        if lock(&self.devices).get(device).is_none() {
            return false;
        }
        let bound = match lock(&self.sessions).get_mut(&slot) {
            Some(entry) => {
                entry.device = Some(device.to_string());
                true
            }
            None => false,
        };
        self.publish();
        bound
    }

    /// Drops `slot`'s entry unless a newer session took the slot over.
    pub(crate) fn unregister_session(&self, slot: u8, generation: u64) {
        let mut sessions = lock(&self.sessions);
        if sessions
            .get(&slot)
            .is_some_and(|entry| entry.generation == generation)
        {
            sessions.remove(&slot);
        }
        drop(sessions);
        self.publish();
    }

    /// Ends every session of `device` (revoked).
    pub(crate) fn cancel_device(&self, device: &str) {
        for entry in lock(&self.sessions).values() {
            if entry.device.as_deref() == Some(device) {
                entry.cancel.cancel();
            }
        }
    }

    /// Ends every session (link lost, remote control turned off).
    pub(crate) fn cancel_all_sessions(&self) {
        for entry in lock(&self.sessions).values() {
            entry.cancel.cancel();
        }
    }

    /// Forgets every session entry once their tasks are gone.
    pub(crate) fn clear_sessions(&self) {
        lock(&self.sessions).clear();
        self.publish();
    }
}
