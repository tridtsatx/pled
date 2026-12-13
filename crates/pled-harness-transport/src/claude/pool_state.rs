//! Internal state and checkout types for [`super::pool::ProcessPool`].

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use tokio::io::BufReader;
use tokio::process::ChildStdout;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::framing::BoundedLineReader;
use super::launch::{ProcessControl, SessionFiles};
use crate::{CLAUDE_ID, EvictNotice, SessionSpec};

pub(crate) type StdoutReader = BoundedLineReader<BufReader<ChildStdout>>;

pub(crate) struct LiveSlot {
    pub(crate) ctl: Arc<ProcessControl>,
    /// Present while idle; checked out (`None`) while a `TurnStream`,
    /// interrupt drain, or `set_model` control exchange owns stdout.
    pub(crate) reader: Option<StdoutReader>,
}

pub(crate) struct DrainSlot {
    pub(crate) rx: watch::Receiver<bool>,
    pub(crate) task: Option<JoinHandle<()>>,
}

pub(crate) struct PoolEntry {
    pub(crate) spec: SessionSpec,
    pub(crate) files: Option<SessionFiles>,
    pub(crate) live: Option<LiveSlot>,
    pub(crate) busy: bool,
    pub(crate) closed: bool,
    pub(crate) last_used: u64,
    pub(crate) external_id: Option<String>,
    pub(crate) last_emitted_session_id: Option<String>,
    pub(crate) pending_seed: Option<String>,
    pub(crate) interrupt_in_flight: Arc<AtomicBool>,
    pub(crate) drain: Option<DrainSlot>,
}

impl PoolEntry {
    pub(crate) fn abort_drain(&mut self) {
        if let Some(mut drain) = self.drain.take()
            && let Some(task) = drain.task.take()
        {
            task.abort();
        }
    }
}

pub(crate) struct PoolState {
    pub(crate) entries: HashMap<u64, PoolEntry>,
    pub(crate) tick: u64,
}

impl PoolState {
    pub(crate) fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.saturating_add(1);
        self.tick
    }

    pub(crate) fn collect_lru_evictions(
        &mut self,
        exclude: u64,
        max_live: usize,
    ) -> (Vec<EvictionWork>, Option<usize>) {
        for (&k, other) in &mut self.entries {
            if k != exclude
                && !other.busy
                && other.live.as_ref().is_some_and(|s| s.ctl.has_exited_sync())
            {
                other.live = None;
            }
        }
        let mut evictions = Vec::new();
        let mut live_count = self.entries.values().filter(|e| e.live.is_some()).count();
        while live_count >= max_live {
            let victim_key = self
                .entries
                .iter()
                .filter(|&(&k, e)| k != exclude && !e.busy && e.live.is_some())
                .min_by_key(|(_, e)| e.last_used)
                .map(|(&k, _)| k);
            let Some(victim_key) = victim_key else { break };
            if let Some(victim) = self.entries.get_mut(&victim_key)
                && let Some(slot) = victim.live.take()
            {
                live_count = live_count.saturating_sub(1);
                evictions.push(EvictionWork {
                    ctl: slot.ctl,
                    notice: EvictNotice {
                        transport: CLAUDE_ID.to_string(),
                        external_id: victim.external_id.clone(),
                        cap: max_live,
                    },
                });
            }
        }
        let overflow = (live_count >= max_live).then_some(live_count);
        (evictions, overflow)
    }
}

pub(crate) struct SpawnPlan {
    pub(crate) spec: SessionSpec,
    pub(crate) files: Option<SessionFiles>,
    pub(crate) resume_id: Option<String>,
    pub(crate) last_emitted_session_id: Option<String>,
    pub(crate) pending_seed: Option<String>,
    pub(crate) evictions: Vec<EvictionWork>,
    pub(crate) soft_overflow_live: Option<usize>,
}

pub(crate) enum AcquireForTurn {
    /// An interrupted turn is draining to `result`; wait on this receiver and retry.
    WaitDrain(watch::Receiver<bool>),
    Reuse {
        ctl: Arc<ProcessControl>,
        reader: StdoutReader,
        last_emitted_session_id: Option<String>,
        pending_seed: Option<String>,
        interrupt_in_flight: Arc<AtomicBool>,
    },
    NeedSpawn(Box<SpawnPlan>),
}

pub(crate) struct EvictionWork {
    pub(crate) ctl: Arc<ProcessControl>,
    pub(crate) notice: EvictNotice,
}

pub(crate) enum SetModelCheckout {
    /// An interrupted turn is draining to `result`; wait on this receiver and retry.
    WaitDrain(watch::Receiver<bool>),
    /// Session had no live process; `spec` was updated in place.
    UpdatedOffline,
    /// Session has a live process; caller should send `set_model` control
    /// request and then call `finish_set_model`.
    Live {
        ctl: Arc<ProcessControl>,
        reader: StdoutReader,
    },
}
