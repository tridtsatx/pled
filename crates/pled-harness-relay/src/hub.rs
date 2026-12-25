//! Rooms and who is in them. All state is in memory and behind one mutex that is never held
//! across an await (every send is a non-blocking `try_send`), so the critical sections are a map
//! lookup and a channel push. `ponytail:` one global lock; shard the room map by id hash if a
//! single relay ever needs more than a few thousand frames per second in total.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message};
use bytes::Bytes;
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::config::Config;
use crate::proxy::rate_limit_key;
use crate::wire::{self, HostFrame};

pub(crate) use crate::wire::close;

/// Data frames queued for a device connection; a sender waits when it is full.
const QUEUE_DEPTH: usize = 8;
/// Maximum queued `DATA` frames one device may hold inside the host's data queue at once.
const PER_DEVICE_QUEUED: usize = 4;
/// WebSocket close code when a host tries to displace a room with a mismatched token.
pub(crate) const CLOSE_HOST_ALREADY_CONNECTED: u16 = 4003;

fn ct_eq(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= a[i] ^ b[i];
    }
    std::hint::black_box(diff) == 0
}

/// One queued data frame, holding an optional per-device permit released after the receiver pops it.
pub struct Outbound {
    pub msg: Message,
    pub(crate) permit: Option<OwnedSemaphorePermit>,
}

pub fn close_message(code: u16, reason: &'static str) -> Message {
    Message::Close(Some(CloseFrame {
        code,
        reason: reason.into(),
    }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Host,
    Device,
}

/// Why a join was turned away; the server maps each to an HTTP status (or WS 4003 for host conflict).
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refuse {
    #[error("too many connections from this address")]
    IpLimit,
    #[error("the relay is full")]
    RoomsFull,
    #[error("no such room (its host is offline)")]
    NoRoom,
    #[error("the room has no free device slot")]
    RoomFull,
    #[error("host already connected")]
    HostAlreadyConnected,
    #[error("shutting down")]
    ShuttingDown,
}

struct Peer {
    id: u64,
    ctrl_tx: mpsc::Sender<Message>,
    tx: mpsc::Sender<Outbound>,
    /// Cancelled when the queue is full (a stalled peer) so its task drops the connection.
    kill: CancellationToken,
}

impl Peer {
    fn send_ctrl(&self, msg: Message) {
        if self.ctrl_tx.try_send(msg).is_err() {
            self.kill.cancel();
        }
    }

    fn delivery(
        &self,
        msg: Message,
        device_inflight: Option<Arc<Semaphore>>,
        kill_on_stall: CancellationToken,
    ) -> Delivery {
        Delivery {
            tx: self.tx.clone(),
            kill_on_stall,
            device_inflight,
            msg,
        }
    }

    fn close(&self, code: u16, reason: &'static str) {
        self.send_ctrl(close_message(code, reason));
    }
}

struct DeviceSlot {
    peer: Peer,
    inflight: Arc<Semaphore>,
}

struct Room {
    host: Peer,
    host_token_digest: Option<[u8; 32]>,
    devices: Vec<Option<DeviceSlot>>,
}

impl Room {
    fn close_devices(&self, code: u16, reason: &'static str) {
        for dev in self.devices.iter().flatten() {
            dev.peer.close(code, reason);
        }
    }
}

#[derive(Default)]
struct State {
    rooms: HashMap<String, Room>,
    per_ip: HashMap<IpAddr, usize>,
}

pub struct Hub {
    cfg: Arc<Config>,
    state: Mutex<State>,
    pub shutdown: CancellationToken,
    next_id: AtomicU64,
    active: AtomicUsize,
    drained: Notify,
}

/// What a connection task gets from a successful join.
pub struct Joined {
    pub member: Membership,
    pub ctrl_rx: mpsc::Receiver<Message>,
    pub inbox: mpsc::Receiver<Outbound>,
    pub kill: CancellationToken,
}

/// A connection's seat in the hub; dropping it frees the seat (and tells the host or the
/// devices), including when the WebSocket upgrade never completes.
pub struct Membership {
    hub: Arc<Hub>,
    ip: IpAddr,
    room: String,
    role: Role,
    id: u64,
    slot: u8,
}

impl Hub {
    pub fn new(cfg: Arc<Config>) -> Arc<Self> {
        Arc::new(Self {
            cfg,
            state: Mutex::new(State::default()),
            shutdown: CancellationToken::new(),
            next_id: AtomicU64::new(1),
            active: AtomicUsize::new(0),
            drained: Notify::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // The critical sections cannot leave the state half-updated, so a poisoned lock is
        // still consistent.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Resolves once no connection is left (used by graceful shutdown).
    pub async fn drained(&self) {
        loop {
            let notified = self.drained.notified();
            if self.active.load(Ordering::Acquire) == 0 {
                return;
            }
            notified.await;
        }
    }

    pub fn join(
        self: &Arc<Self>,
        role: Role,
        room: &str,
        ip: IpAddr,
        host_token_digest: Option<[u8; 32]>,
    ) -> Result<Joined, Refuse> {
        if self.shutdown.is_cancelled() {
            return Err(Refuse::ShuttingDown);
        }
        let ip_key = rate_limit_key(ip);
        let (ctrl_depth, data_depth) = match role {
            Role::Host => {
                let devices = usize::from(self.cfg.max_devices);
                (
                    (devices.saturating_mul(2) + 16).max(32),
                    devices.saturating_mul(PER_DEVICE_QUEUED).clamp(16, 64),
                )
            }
            Role::Device => (8, QUEUE_DEPTH),
        };
        let (ctrl_tx, ctrl_rx) = mpsc::channel(ctrl_depth);
        let (tx, inbox) = mpsc::channel(data_depth);
        let kill = CancellationToken::new();
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let peer = Peer {
            id,
            ctrl_tx,
            tx,
            kill: kill.clone(),
        };
        let mut slot = 0;
        {
            let mut st = self.lock();
            if st.per_ip.get(&ip_key).copied().unwrap_or(0) >= self.cfg.max_conns_per_ip {
                return Err(Refuse::IpLimit);
            }
            match role {
                Role::Host => {
                    if let Some(existing) = st.rooms.get(room) {
                        if let Some(expected) = &existing.host_token_digest
                            && !host_token_digest.is_some_and(|got| ct_eq(expected, &got))
                        {
                            return Err(Refuse::HostAlreadyConnected);
                        }
                    } else if st.rooms.len() >= self.cfg.max_rooms {
                        return Err(Refuse::RoomsFull);
                    }
                    peer.send_ctrl(Message::Binary(wire::hello(self.cfg.max_devices)));
                    let new = Room {
                        host: peer,
                        host_token_digest,
                        devices: (0..self.cfg.max_devices).map(|_| None).collect(),
                    };
                    if let Some(old) = st.rooms.insert(room.to_owned(), new) {
                        old.host
                            .close(close::REPLACED, "another host took this room");
                        old.close_devices(close::REPLACED, "another host took this room");
                    }
                    self.note_rooms(&st);
                }
                Role::Device => {
                    let r = st.rooms.get_mut(room).ok_or(Refuse::NoRoom)?;
                    let free = r
                        .devices
                        .iter()
                        .position(Option::is_none)
                        .ok_or(Refuse::RoomFull)?;
                    // Fits u8: `max_devices` is a u8.
                    slot = free as u8;
                    r.devices[free] = Some(DeviceSlot {
                        peer,
                        inflight: Arc::new(Semaphore::new(PER_DEVICE_QUEUED)),
                    });
                    r.host.send_ctrl(Message::Binary(wire::joined(slot)));
                }
            }
            *st.per_ip.entry(ip_key).or_default() += 1;
        }
        self.active.fetch_add(1, Ordering::AcqRel);
        Ok(Joined {
            member: Membership {
                hub: Arc::clone(self),
                ip: ip_key,
                room: room.to_owned(),
                role,
                id,
                slot,
            },
            ctrl_rx,
            inbox,
            kill,
        })
    }

    fn leave(&self, m: &Membership) {
        {
            let mut st = self.lock();
            match m.role {
                Role::Host => {
                    if st.rooms.get(&m.room).is_some_and(|r| r.host.id == m.id)
                        && let Some(room) = st.rooms.remove(&m.room)
                    {
                        room.close_devices(close::HOST_GONE, "host offline");
                    }
                    self.note_rooms(&st);
                }
                Role::Device => {
                    if let Some(r) = st.rooms.get_mut(&m.room) {
                        let slot = &mut r.devices[usize::from(m.slot)];
                        if slot.as_ref().is_some_and(|d| d.peer.id == m.id) {
                            *slot = None;
                            r.host.send_ctrl(Message::Binary(wire::left(m.slot)));
                        }
                    }
                }
            }
            if let Some(n) = st.per_ip.get_mut(&m.ip) {
                *n -= 1;
                if *n == 0 {
                    st.per_ip.remove(&m.ip);
                }
            }
        }
        if self.active.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.drained.notify_waiters();
        }
    }

    /// Tells the test probe how many rooms exist.
    #[cfg(feature = "testing")]
    fn note_rooms(&self, st: &State) {
        if let Some(probe) = &self.cfg.probe {
            probe.set_rooms(st.rooms.len());
        }
    }

    #[cfg(not(feature = "testing"))]
    fn note_rooms(&self, _st: &State) {}

    #[cfg(test)]
    pub fn room_count(&self) -> usize {
        self.lock().rooms.len()
    }
}

impl Membership {
    pub fn role(&self) -> Role {
        self.role
    }

    /// A device payload goes to the host, tagged with this device's slot and bounded by the
    /// device's own in-flight quota so one device cannot fill the host queue or kill the host.
    #[must_use]
    pub fn forward_device(&self, payload: &[u8]) -> Option<Delivery> {
        let st = self.hub.lock();
        // The id check keeps a device of a replaced host from reaching the new host's room.
        let r = st.rooms.get(&self.room)?;
        let dev = r.devices[usize::from(self.slot)]
            .as_ref()
            .filter(|d| d.peer.id == self.id)?;
        Some(r.host.delivery(
            Message::Binary(wire::data(self.slot, payload)),
            Some(Arc::clone(&dev.inflight)),
            dev.peer.kill.clone(),
        ))
    }

    /// The host's instruction. A slot that is empty (the device just left) is not an error.
    /// `Data` is returned for the caller to deliver; a kick is queued at once on the control queue.
    #[must_use]
    pub fn forward_host(&self, frame: HostFrame) -> Option<Delivery> {
        let st = self.hub.lock();
        let r = st.rooms.get(&self.room).filter(|r| r.host.id == self.id)?;
        let (slot, kick, payload) = match frame {
            HostFrame::Data { slot, payload } => (slot, false, payload),
            HostFrame::Kick { slot } => (slot, true, Bytes::new()),
        };
        let dev = r.devices.get(usize::from(slot)).and_then(Option::as_ref)?;
        if kick {
            dev.peer.close(close::KICKED, "removed by the host");
            None
        } else {
            Some(
                dev.peer
                    .delivery(Message::Binary(payload), None, dev.peer.kill.clone()),
            )
        }
    }
}

/// A frame on its way into a peer's data queue, awaited outside the hub lock.
pub struct Delivery {
    tx: mpsc::Sender<Outbound>,
    kill_on_stall: CancellationToken,
    device_inflight: Option<Arc<Semaphore>>,
    msg: Message,
}

impl Delivery {
    /// Queues the frame. A full queue makes the sender wait (its own socket is not read
    /// meanwhile, so TCP slows the sender down); a stall cancels `kill_on_stall` (the device
    /// for both directions, never the host).
    pub async fn deliver(self, stall: Duration) {
        let permit = if let Some(sem) = self.device_inflight {
            match timeout(stall, sem.acquire_owned()).await {
                Ok(Ok(permit)) => Some(permit),
                Ok(Err(_)) => return,
                Err(_) => {
                    self.kill_on_stall.cancel();
                    return;
                }
            }
        } else {
            None
        };
        let item = Outbound {
            msg: self.msg,
            permit,
        };
        let item = match self.tx.try_send(item) {
            Ok(()) | Err(mpsc::error::TrySendError::Closed(_)) => return,
            Err(mpsc::error::TrySendError::Full(item)) => item,
        };
        if timeout(stall, self.tx.send(item)).await.is_err() {
            self.kill_on_stall.cancel();
        }
    }
}

impl Drop for Membership {
    fn drop(&mut self) {
        self.hub.leave(self);
    }
}

#[cfg(test)]
#[path = "hub_tests.rs"]
mod hub_tests;
