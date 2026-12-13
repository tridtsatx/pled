//! Cancel-safe RAII guards for `ClaudeSession::send`, `ClaudeSession::set_model`,
//! and `TurnStream` (including bounded interrupt draining on drop).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::events::{DecodedLine, EventDecoder};
use super::framing::{LineRead, is_oversized_result_line};
use super::launch::ProcessControl;
use super::pool::{ProcessPool, StdoutReader};

struct DrainNotifyGuard(tokio::sync::watch::Sender<bool>);

impl Drop for DrainNotifyGuard {
    fn drop(&mut self) {
        let _ = self.0.send(true);
    }
}

/// Spawn a bounded background drain task that reads stdout until `result` so an
/// interrupted Claude Code process stays alive instead of being SIGKILLed.
pub(crate) fn start_interrupt_drain(
    pool: &Arc<ProcessPool>,
    key: u64,
    ctl: Arc<ProcessControl>,
    mut reader: StdoutReader,
    last_emitted_session_id: Option<String>,
    drain_timeout: Duration,
    handle: &tokio::runtime::Handle,
) {
    let (tx, rx) = tokio::sync::watch::channel(false);
    if !pool.register_drain(key, &ctl, rx) {
        ctl.kill_sync();
        return;
    }

    let pool_task = Arc::clone(pool);
    let ctl_task = Arc::clone(&ctl);
    let task = handle.spawn(async move {
        let _notify = DrainNotifyGuard(tx);
        let mut decoder = EventDecoder::new(last_emitted_session_id);
        let drained = tokio::time::timeout(
            drain_timeout,
            drain_until_result(&pool_task, key, &mut reader, &mut decoder),
        )
        .await;

        match drained {
            Ok(true) => {
                let last_emitted = decoder.last_emitted_session_id().map(ToString::to_string);
                pool_task.finish_turn_clean(key, &ctl_task, reader, last_emitted);
            }
            Ok(false) | Err(_) => {
                log::warn!(
                    "Claude Code interrupt drain did not reach result within {}ms; killing process",
                    drain_timeout.as_millis()
                );
                pool_task.abort_turn_sync(key, &ctl_task);
            }
        }
    });

    pool.attach_drain_task(key, &ctl, task);
}

/// Default bounded timeout for draining stdout until `result` after an interrupt.
pub(crate) const DEFAULT_INTERRUPT_DRAIN_TIMEOUT: Duration = Duration::from_secs(5);

enum SendGuardState {
    Disarmed,
    Spawning,
    CheckedOut {
        ctl: Arc<ProcessControl>,
        reader: Option<StdoutReader>,
        last_emitted_session_id: Option<String>,
        stdin_dirty: bool,
    },
}

/// RAII guard installed immediately after `ProcessPool::begin_turn`.
///
/// Guarantees that dropping `ClaudeSession::send`'s future at any `.await`
/// point (mid-eviction, mid-spawn, or mid-stdin write) always resets `busy` and
/// kills any half-written process so the session remains usable for the next turn.
pub(crate) struct SendGuard {
    pool: Arc<ProcessPool>,
    key: u64,
    state: SendGuardState,
}

impl SendGuard {
    pub(crate) fn spawning(pool: Arc<ProcessPool>, key: u64) -> Self {
        Self {
            pool,
            key,
            state: SendGuardState::Spawning,
        }
    }

    pub(crate) fn checked_out(
        pool: Arc<ProcessPool>,
        key: u64,
        ctl: Arc<ProcessControl>,
        reader: StdoutReader,
        last_emitted_session_id: Option<String>,
    ) -> Self {
        Self {
            pool,
            key,
            state: SendGuardState::CheckedOut {
                ctl,
                reader: Some(reader),
                last_emitted_session_id,
                stdin_dirty: false,
            },
        }
    }

    pub(crate) fn install_checked_out(
        &mut self,
        ctl: Arc<ProcessControl>,
        reader: StdoutReader,
        last_emitted_session_id: Option<String>,
    ) {
        self.state = SendGuardState::CheckedOut {
            ctl,
            reader: Some(reader),
            last_emitted_session_id,
            stdin_dirty: false,
        };
    }

    /// Mark that we are about to write to stdin; any drop/error after this
    /// point must kill the process rather than returning it to the pool.
    pub(crate) fn mark_stdin_dirty(&mut self) -> Option<Arc<ProcessControl>> {
        match &mut self.state {
            SendGuardState::CheckedOut {
                ctl, stdin_dirty, ..
            } => {
                *stdin_dirty = true;
                Some(Arc::clone(ctl))
            }
            SendGuardState::Disarmed | SendGuardState::Spawning => None,
        }
    }

    /// Disarm the guard and convert it into a `TurnLease` + `last_emitted_session_id`.
    pub(crate) fn into_turn_lease(
        mut self,
        interrupt_in_flight: Arc<AtomicBool>,
        drain_timeout: Duration,
    ) -> Option<(TurnLease, Option<String>)> {
        let state = std::mem::replace(&mut self.state, SendGuardState::Disarmed);
        match state {
            SendGuardState::CheckedOut {
                ctl,
                reader,
                last_emitted_session_id,
                ..
            } => Some((
                TurnLease {
                    pool: Arc::clone(&self.pool),
                    key: self.key,
                    ctl,
                    reader,
                    interrupt_in_flight,
                    last_emitted_session_id: last_emitted_session_id.clone(),
                    drain_timeout,
                },
                last_emitted_session_id,
            )),
            SendGuardState::Disarmed | SendGuardState::Spawning => None,
        }
    }
}

impl Drop for SendGuard {
    fn drop(&mut self) {
        let state = std::mem::replace(&mut self.state, SendGuardState::Disarmed);
        match state {
            SendGuardState::Disarmed => {}
            SendGuardState::Spawning => {
                self.pool.cancel_spawn(self.key);
            }
            SendGuardState::CheckedOut {
                ctl,
                reader,
                last_emitted_session_id,
                stdin_dirty,
            } => {
                if !stdin_dirty && let Some(reader) = reader {
                    self.pool
                        .finish_turn_clean(self.key, &ctl, reader, last_emitted_session_id);
                } else {
                    self.pool.finish_turn_dead(self.key, &ctl);
                    ctl.kill_sync();
                }
            }
        }
    }
}

/// RAII guard installed immediately after `ProcessPool::begin_set_model` checks
/// out a live process. Ensures `busy` is always released even if the future is
/// dropped mid-write or mid-read.
pub(crate) struct SetModelGuard {
    pool: Arc<ProcessPool>,
    key: u64,
    ctl: Arc<ProcessControl>,
    reader: Option<StdoutReader>,
    dirty: bool,
    disarmed: bool,
}

impl SetModelGuard {
    pub(crate) fn new(
        pool: Arc<ProcessPool>,
        key: u64,
        ctl: Arc<ProcessControl>,
        reader: StdoutReader,
    ) -> Self {
        Self {
            pool,
            key,
            ctl,
            reader: Some(reader),
            dirty: false,
            disarmed: false,
        }
    }

    pub(crate) fn ctl(&self) -> Arc<ProcessControl> {
        Arc::clone(&self.ctl)
    }

    pub(crate) fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub(crate) fn reader_mut(&mut self) -> Option<&mut StdoutReader> {
        self.reader.as_mut()
    }

    pub(crate) fn finish_clean(mut self, new_model: Option<String>) {
        self.disarmed = true;
        let reader = self.reader.take();
        self.pool
            .finish_set_model(self.key, &self.ctl, reader, new_model);
    }

    pub(crate) fn finish_dead(mut self, kill: bool) {
        self.disarmed = true;
        self.reader = None;
        self.pool.finish_set_model(self.key, &self.ctl, None, None);
        if kill {
            self.ctl.kill_sync();
        }
    }
}

impl Drop for SetModelGuard {
    fn drop(&mut self) {
        if self.disarmed {
            return;
        }
        if !self.dirty
            && let Some(reader) = self.reader.take()
        {
            self.pool
                .finish_set_model(self.key, &self.ctl, Some(reader), None);
        } else {
            self.reader = None;
            self.pool.finish_set_model(self.key, &self.ctl, None, None);
            self.ctl.kill_sync();
        }
    }
}

/// Ensures a checked-out process is returned cleanly to the pool on `result`,
/// drained with a bounded timeout when dropped while an interrupt is in flight,
/// or killed synchronously if dropped unexpectedly without an interrupt.
pub(crate) struct TurnLease {
    pub(crate) pool: Arc<ProcessPool>,
    pub(crate) key: u64,
    pub(crate) ctl: Arc<ProcessControl>,
    pub(crate) reader: Option<StdoutReader>,
    pub(crate) interrupt_in_flight: Arc<AtomicBool>,
    pub(crate) last_emitted_session_id: Option<String>,
    pub(crate) drain_timeout: Duration,
}

impl TurnLease {
    pub(crate) fn note_session_id(&mut self, id: &str) {
        self.last_emitted_session_id = Some(id.to_string());
    }

    pub(crate) fn finish_clean(&mut self, last_emitted_session_id: Option<String>) {
        if let Some(reader) = self.reader.take() {
            self.interrupt_in_flight.store(false, Ordering::Release);
            self.pool
                .finish_turn_clean(self.key, &self.ctl, reader, last_emitted_session_id);
        }
    }

    pub(crate) fn finish_dead(&mut self) {
        self.reader = None;
        self.interrupt_in_flight.store(false, Ordering::Release);
        self.pool.finish_turn_dead(self.key, &self.ctl);
    }
}

impl Drop for TurnLease {
    fn drop(&mut self) {
        let Some(reader) = self.reader.take() else {
            return;
        };
        if self.interrupt_in_flight.load(Ordering::Acquire)
            && let Ok(handle) = tokio::runtime::Handle::try_current()
        {
            start_interrupt_drain(
                &self.pool,
                self.key,
                Arc::clone(&self.ctl),
                reader,
                self.last_emitted_session_id.take(),
                self.drain_timeout,
                &handle,
            );
            return;
        }
        self.pool.abort_turn_sync(self.key, &self.ctl);
    }
}

/// Read and discard stdout frames until the turn-ending `result` arrives.
/// Returns `true` if `result` was reached cleanly and the process can be reused.
pub(crate) async fn drain_until_result(
    pool: &ProcessPool,
    key: u64,
    reader: &mut StdoutReader,
    decoder: &mut EventDecoder,
) -> bool {
    loop {
        match reader.next_line().await {
            Ok(LineRead::Eof) | Err(_) => return false,
            Ok(LineRead::Oversized { prefix, .. }) => {
                if is_oversized_result_line(&prefix) {
                    return true;
                }
            }
            Ok(LineRead::Line(raw)) => match decoder.decode_line(&raw) {
                Ok(DecodedLine::Continue { session_id, .. }) => {
                    if let Some(id) = session_id {
                        pool.set_external_id(key, id);
                    }
                }
                Ok(DecodedLine::TurnFinished { session_id, .. })
                | Ok(DecodedLine::TurnError { session_id, .. }) => {
                    if let Some(id) = session_id {
                        pool.set_external_id(key, id);
                    }
                    return true;
                }
                Err(_) => return false,
            },
        }
    }
}
