//! The host's state shared by the settings loop, the relay link, the device sessions and
//! the handle the daemon holds. Lock order when more than one is needed:
//! `pairing` -> `devices` -> `sessions`. No lock is ever held across an `.await`.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use pled_harness_types::{RemoteLinkState, RemoteStatus};
use tokio::sync::watch;
use tokio::task::AbortHandle;
use tokio_util::sync::CancellationToken;

use crate::devices::{DeviceRecord, DeviceStore};
use crate::error::RemoteError;
use crate::identity;
use crate::keys::{KeyPair, PublicKey, room_id_hex};
use crate::pairing::PairingBook;

pub(crate) enum PairCommitError {
    /// The offer was already consumed, replaced, cancelled, or expired.
    OfferClosed,
    /// Saving the device failed (device limit reached or IO error); offer stays open.
    Device(RemoteError),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Settings {
    pub enabled: bool,
    pub relay_url: String,
}

/// Identifies a session slot without letting relay slots collide with loopback TCP slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SessionSlot {
    Relay(u8),
    Local(u64),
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
    pub local_listen: watch::Sender<Option<String>>,
    local_addr: Mutex<Option<SocketAddr>>,
    identity: Mutex<Option<Arc<KeyPair>>>,
    devices: Mutex<DeviceStore>,
    pairing: Mutex<PairingBook>,
    expiry: Mutex<Option<AbortHandle>>,
    sessions: Mutex<HashMap<SessionSlot, SessionEntry>>,
    local_slots: AtomicU64,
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
    pub(crate) fn new(
        dir: PathBuf,
        settings: Settings,
        local_listen: Option<String>,
    ) -> Result<Arc<Self>, RemoteError> {
        let devices = DeviceStore::load(&dir)?;
        let identity = identity::load_existing(&dir)?.map(Arc::new);
        let (settings_tx, _) = watch::channel(settings);
        let (local_listen_tx, _) = watch::channel(local_listen);
        let (status_tx, _) = watch::channel(RemoteStatus::default());
        let shared = Arc::new(Self {
            dir,
            settings: settings_tx,
            local_listen: local_listen_tx,
            local_addr: Mutex::new(None),
            identity: Mutex::new(identity),
            devices: Mutex::new(devices),
            pairing: Mutex::new(PairingBook::default()),
            expiry: Mutex::new(None),
            sessions: Mutex::new(HashMap::new()),
            local_slots: AtomicU64::new(0),
            generations: AtomicU64::new(0),
            link: Mutex::new(Link::default()),
            status: status_tx,
            shutdown: CancellationToken::new(),
        });
        shared.publish();
        Ok(shared)
    }

    pub(crate) fn local_addr(&self) -> Option<SocketAddr> {
        *lock(&self.local_addr)
    }

    pub(crate) fn set_local_addr(&self, addr: Option<SocketAddr>) {
        *lock(&self.local_addr) = addr;
        self.publish();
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
        let local_listen = lock(&self.local_addr).map(|addr| addr.to_string());
        let status = RemoteStatus {
            enabled: settings.enabled,
            link: link.state,
            relay_url: settings.relay_url,
            room_id,
            detail: link.detail,
            devices,
            pairing_expires_at,
            local_listen,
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

    /// Room for one more relay session (`cap` is the relay's device limit from its `HELLO`):
    /// registers `slot` and returns its generation; `None` when the relay side is full.
    pub(crate) fn register_relay_session(
        &self,
        slot: u8,
        cancel: CancellationToken,
        cap: usize,
    ) -> Option<u64> {
        let key = SessionSlot::Relay(slot);
        let mut sessions = lock(&self.sessions);
        let count = sessions
            .keys()
            .filter(|existing| matches!(existing, SessionSlot::Relay(_)))
            .count();
        if count >= cap && !sessions.contains_key(&key) {
            return None;
        }
        let generation = self.generations.fetch_add(1, Ordering::Relaxed);
        let entry = SessionEntry {
            generation,
            device: None,
            cancel,
        };
        if let Some(old) = sessions.insert(key, entry) {
            old.cancel.cancel();
        }
        Some(generation)
    }

    /// Registers one loopback TCP session if below `cap`.
    pub(crate) fn register_local_session(
        &self,
        cancel: CancellationToken,
        cap: usize,
    ) -> Option<(SessionSlot, u64)> {
        let mut sessions = lock(&self.sessions);
        let count = sessions
            .keys()
            .filter(|existing| matches!(existing, SessionSlot::Local(_)))
            .count();
        if count >= cap {
            return None;
        }
        let key = SessionSlot::Local(self.local_slots.fetch_add(1, Ordering::Relaxed));
        let generation = self.generations.fetch_add(1, Ordering::Relaxed);
        sessions.insert(
            key,
            SessionEntry {
                generation,
                device: None,
                cancel,
            },
        );
        Some((key, generation))
    }

    /// Atomically verifies `offer_id` is still active, checks device capacity, persists the
    /// device, and consumes `offer_id`. Lock order: `pairing` -> `devices`.
    pub(crate) fn commit_pairing(
        &self,
        offer_id: u64,
        name: &str,
        public: &PublicKey,
        now: i64,
    ) -> Result<DeviceRecord, PairCommitError> {
        let result = {
            let mut pairing = lock(&self.pairing);
            if !pairing.has_matching(offer_id, now) {
                return Err(PairCommitError::OfferClosed);
            }
            let mut devices = lock(&self.devices);
            let record = devices
                .upsert(name, public, now)
                .map_err(PairCommitError::Device)?;
            let consumed = pairing.consume_matching(offer_id, now);
            debug_assert!(consumed, "pairing lock held since has_matching");
            record
        };
        self.set_expiry_task(None);
        self.publish();
        Ok(result)
    }

    /// Names the device of `slot`'s session if the device is still paired and the slot's
    /// generation matches and is not cancelled. Lock order: `devices` -> `sessions`.
    pub(crate) fn bind_device(&self, slot: SessionSlot, generation: u64, device: &str) -> bool {
        let bound = {
            let devices = lock(&self.devices);
            if devices.get(device).is_none() {
                return false;
            }
            let mut sessions = lock(&self.sessions);
            match sessions.get_mut(&slot) {
                Some(entry) if entry.generation == generation && !entry.cancel.is_cancelled() => {
                    entry.device = Some(device.to_string());
                    true
                }
                _ => false,
            }
        };
        if bound {
            self.publish();
        }
        bound
    }

    /// Atomically removes `id` from paired devices and cancels every active session bound
    /// to it. Lock order: `devices` -> `sessions`.
    pub(crate) fn revoke_device(&self, id: &str) -> Result<bool, RemoteError> {
        let removed = {
            let mut devices = lock(&self.devices);
            let removed = devices.revoke(id)?;
            if removed.is_some() {
                let sessions = lock(&self.sessions);
                for entry in sessions.values() {
                    if entry.device.as_deref() == Some(id) {
                        entry.cancel.cancel();
                    }
                }
            }
            removed.is_some()
        };
        if removed {
            self.publish();
        }
        Ok(removed)
    }

    /// Drops `slot`'s entry unless a newer session took the slot over.
    pub(crate) fn unregister_session(&self, slot: SessionSlot, generation: u64) {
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

    /// Ends every relay session (link lost, external remote control turned off).
    pub(crate) fn cancel_relay_sessions(&self) {
        for (key, entry) in lock(&self.sessions).iter() {
            if matches!(key, SessionSlot::Relay(_)) {
                entry.cancel.cancel();
            }
        }
    }

    /// Forgets every relay session entry once their tasks are gone.
    pub(crate) fn clear_relay_sessions(&self) {
        lock(&self.sessions).retain(|key, _| !matches!(key, SessionSlot::Relay(_)));
        self.publish();
    }

    /// Ends every loopback TCP session (listener stopped or reconfigured).
    pub(crate) fn cancel_local_sessions(&self) {
        for (key, entry) in lock(&self.sessions).iter() {
            if matches!(key, SessionSlot::Local(_)) {
                entry.cancel.cancel();
            }
        }
    }

    /// Forgets every loopback TCP session entry once their tasks are gone.
    pub(crate) fn clear_local_sessions(&self) {
        lock(&self.sessions).retain(|key, _| !matches!(key, SessionSlot::Local(_)));
        self.publish();
    }

    /// Ends every session across both relay and loopback TCP (host shutting down).
    pub(crate) fn cancel_all_sessions(&self) {
        for entry in lock(&self.sessions).values() {
            entry.cancel.cancel();
        }
    }
}

#[cfg(test)]
#[path = "shared_tests.rs"]
mod shared_tests;
