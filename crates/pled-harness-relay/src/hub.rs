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
use tokio::sync::{Notify, mpsc};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::config::Config;
use crate::wire::{self, HostFrame};

pub(crate) use crate::wire::close;

/// Frames queued for one connection; a sender waits when it is full.
const QUEUE_DEPTH: usize = 8;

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

/// Why a join was turned away; the server maps each to an HTTP status.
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
    #[error("shutting down")]
    ShuttingDown,
}

struct Peer {
    id: u64,
    tx: mpsc::Sender<Message>,
    /// Cancelled when the queue is full (a stalled peer) so its task drops the connection.
    kill: CancellationToken,
}

impl Peer {
    fn send(&self, msg: Message) {
        if self.tx.try_send(msg).is_err() {
            self.kill.cancel();
        }
    }

    fn delivery(&self, msg: Message) -> Delivery {
        Delivery {
            tx: self.tx.clone(),
            kill: self.kill.clone(),
            msg,
        }
    }

    fn close(&self, code: u16, reason: &'static str) {
        self.send(close_message(code, reason));
    }
}

struct Room {
    host: Peer,
    devices: Vec<Option<Peer>>,
}

impl Room {
    fn close_devices(&self, code: u16, reason: &'static str) {
        for dev in self.devices.iter().flatten() {
            dev.close(code, reason);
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
    pub inbox: mpsc::Receiver<Message>,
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

    pub fn join(self: &Arc<Self>, role: Role, room: &str, ip: IpAddr) -> Result<Joined, Refuse> {
        if self.shutdown.is_cancelled() {
            return Err(Refuse::ShuttingDown);
        }
        let (tx, inbox) = mpsc::channel(QUEUE_DEPTH);
        let kill = CancellationToken::new();
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let peer = Peer {
            id,
            tx,
            kill: kill.clone(),
        };
        let mut slot = 0;
        {
            let mut st = self.lock();
            if st.per_ip.get(&ip).copied().unwrap_or(0) >= self.cfg.max_conns_per_ip {
                return Err(Refuse::IpLimit);
            }
            match role {
                Role::Host => {
                    if !st.rooms.contains_key(room) && st.rooms.len() >= self.cfg.max_rooms {
                        return Err(Refuse::RoomsFull);
                    }
                    peer.send(Message::Binary(wire::hello(self.cfg.max_devices)));
                    let new = Room {
                        host: peer,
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
                    r.devices[free] = Some(peer);
                    r.host.send(Message::Binary(wire::joined(slot)));
                }
            }
            *st.per_ip.entry(ip).or_default() += 1;
        }
        self.active.fetch_add(1, Ordering::AcqRel);
        Ok(Joined {
            member: Membership {
                hub: Arc::clone(self),
                ip,
                room: room.to_owned(),
                role,
                id,
                slot,
            },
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
                        if slot.as_ref().is_some_and(|d| d.id == m.id) {
                            *slot = None;
                            r.host.send(Message::Binary(wire::left(m.slot)));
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

    /// A device payload goes to the host, tagged with this device's slot. The caller awaits
    /// [`Delivery::deliver`]: a full host queue holds this device's reads back instead of
    /// dropping the host.
    #[must_use]
    pub fn forward_device(&self, payload: &[u8]) -> Option<Delivery> {
        let st = self.hub.lock();
        // The id check keeps a device of a replaced host from reaching the new host's room.
        let r = st.rooms.get(&self.room)?;
        r.devices[usize::from(self.slot)]
            .as_ref()
            .filter(|d| d.id == self.id)?;
        Some(
            r.host
                .delivery(Message::Binary(wire::data(self.slot, payload))),
        )
    }

    /// The host's instruction. A slot that is empty (the device just left) is not an error.
    /// `Data` is returned for the caller to deliver; a kick is queued at once.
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
            dev.close(close::KICKED, "removed by the host");
            None
        } else {
            Some(dev.delivery(Message::Binary(payload)))
        }
    }
}

/// A frame on its way into a peer's queue, awaited outside the hub lock.
pub struct Delivery {
    tx: mpsc::Sender<Message>,
    kill: CancellationToken,
    msg: Message,
}

impl Delivery {
    /// Queues the frame. A full queue makes the sender wait (its own socket is not read
    /// meanwhile, so TCP slows the sender down); a peer that takes no frame for `stall` has
    /// stopped reading and is dropped rather than buffered.
    pub async fn deliver(self, stall: Duration) {
        let msg = match self.tx.try_send(self.msg) {
            Ok(()) | Err(mpsc::error::TrySendError::Closed(_)) => return,
            Err(mpsc::error::TrySendError::Full(msg)) => msg,
        };
        if timeout(stall, self.tx.send(msg)).await.is_err() {
            self.kill.cancel();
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
