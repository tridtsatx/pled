//! `ClaudeSession`: implements `TransportSession` over a lazy, LRU-pooled
//! `claude -p --input-format stream-json --output-format stream-json` process.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_types::Effort;

use super::control::{self, ControlResponse};
use super::events::{DecodedLine, EventDecoder};
use super::framing::{DEFAULT_MAX_LINE_BYTES, LineRead, is_oversized_result_line};
use super::guards::{DEFAULT_INTERRUPT_DRAIN_TIMEOUT, SendGuard, SetModelGuard, TurnLease};
use super::launch::{SessionFiles, spawn_process};
use super::pool::{AcquireForTurn, ProcessPool, SetModelCheckout};
use super::wire::encode_user_message;
use crate::{TransportError, TransportEvent, TransportSession, TurnStream, UserInput};

/// Grace period for `close()` after closing stdin before escalating to process-group kill.
const CLOSE_GRACE: Duration = Duration::from_millis(500);

/// Timeout waiting for `control_response` to a `set_model` control request.
const SET_MODEL_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) struct ClaudeSession {
    pool: Arc<ProcessPool>,
    key: u64,
    max_line_bytes: usize,
    interrupt_drain_timeout: Duration,
}

impl ClaudeSession {
    pub(crate) fn new(pool: Arc<ProcessPool>, key: u64) -> Self {
        Self {
            pool,
            key,
            max_line_bytes: DEFAULT_MAX_LINE_BYTES,
            interrupt_drain_timeout: DEFAULT_INTERRUPT_DRAIN_TIMEOUT,
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn with_interrupt_drain_timeout(mut self, timeout: Duration) -> Self {
        self.interrupt_drain_timeout = timeout;
        self
    }
}

impl Drop for ClaudeSession {
    fn drop(&mut self) {
        self.pool.remove_on_drop(self.key);
    }
}

#[async_trait]
impl TransportSession for ClaudeSession {
    fn external_id(&self) -> Option<String> {
        self.pool.external_id(self.key)
    }

    async fn send(&self, input: UserInput) -> Result<TurnStream, TransportError> {
        let checkout = loop {
            match self.pool.begin_turn(self.key)? {
                AcquireForTurn::WaitDrain(mut rx) => {
                    let _ = rx.wait_for(|&done| done).await;
                }
                other => break other,
            }
        };

        let (mut guard, pending_seed, interrupt_in_flight) = match checkout {
            AcquireForTurn::WaitDrain(_) => {
                // Unreachable: handled by the loop above.
                return Err(TransportError::Protocol(
                    "unexpected drain wait state".to_string(),
                ));
            }
            AcquireForTurn::Reuse {
                ctl,
                reader,
                last_emitted_session_id,
                pending_seed,
                interrupt_in_flight,
            } => (
                SendGuard::checked_out(
                    Arc::clone(&self.pool),
                    self.key,
                    ctl,
                    reader,
                    last_emitted_session_id,
                ),
                pending_seed,
                interrupt_in_flight,
            ),
            AcquireForTurn::NeedSpawn(plan) => {
                let mut guard = SendGuard::spawning(Arc::clone(&self.pool), self.key);
                let super::pool::SpawnPlan {
                    spec,
                    files,
                    resume_id,
                    last_emitted_session_id,
                    pending_seed,
                    evictions,
                    soft_overflow_live,
                } = *plan;
                if let Some(live_count) = soft_overflow_live {
                    log::warn!(
                        "ClaudeTransport live process cap ({}) reached with {live_count} busy processes; allowing soft overflow",
                        self.pool.config().max_live.max(1),
                    );
                }

                self.pool.run_evictions(evictions).await;
                if self.pool.is_closed(self.key) {
                    return Err(TransportError::Cancelled);
                }

                let files = match files {
                    Some(existing)
                        if existing.system_prompt_path.exists()
                            && existing.mcp_config_path.exists() =>
                    {
                        existing
                    }
                    _ => {
                        let created = SessionFiles::create(&self.pool.config().runtime_dir, &spec)?;
                        self.pool.store_files(self.key, created.clone());
                        created
                    }
                };

                let spawned = spawn_process(
                    self.pool.config(),
                    &spec,
                    &files,
                    resume_id.as_deref(),
                    self.max_line_bytes,
                )?;
                let (ctl, reader, interrupt_in_flight) =
                    self.pool.install_spawned(self.key, spawned)?;
                guard.install_checked_out(ctl, reader, last_emitted_session_id);
                (guard, pending_seed, interrupt_in_flight)
            }
        };

        let line = encode_user_message(&input, pending_seed.as_deref()).map_err(|err| {
            TransportError::Protocol(format!("failed to serialize user input: {err}"))
        })?;

        let ctl = guard.mark_stdin_dirty().ok_or_else(|| {
            TransportError::Protocol("send guard missing process control".to_string())
        })?;
        ctl.write_line(&line).await?;

        if pending_seed.is_some() {
            self.pool.clear_pending_seed(self.key);
        }

        let (lease, last_emitted_session_id) = guard
            .into_turn_lease(interrupt_in_flight, self.interrupt_drain_timeout)
            .ok_or_else(|| TransportError::Protocol("send guard missing lease".to_string()))?;

        let state = TurnStreamState {
            lease,
            decoder: EventDecoder::new(last_emitted_session_id),
            pending_events: VecDeque::new(),
            pending_error: None,
            done: false,
        };

        let stream = futures::stream::unfold(state, |mut state| async move {
            loop {
                if let Some(event) = state.pending_events.pop_front() {
                    return Some((Ok(event), state));
                }

                if let Some(err) = state.pending_error.take() {
                    state.done = true;
                    return Some((Err(err), state));
                }

                if state.done {
                    return None;
                }

                let next = {
                    let interrupted = state.lease.interrupt_in_flight.load(Ordering::Acquire);
                    let drain_timeout = state.lease.drain_timeout;
                    let reader = state.lease.reader.as_mut()?;
                    if interrupted {
                        match tokio::time::timeout(drain_timeout, reader.next_line()).await {
                            Ok(res) => res,
                            Err(_) => {
                                let ctl = Arc::clone(&state.lease.ctl);
                                state.lease.finish_dead();
                                ctl.kill_sync();
                                state.done = true;
                                return Some((Err(TransportError::Cancelled), state));
                            }
                        }
                    } else {
                        reader.next_line().await
                    }
                };

                match next {
                    Ok(LineRead::Oversized {
                        discarded_bytes,
                        prefix,
                    }) => {
                        let max_bytes = state
                            .lease
                            .reader
                            .as_ref()
                            .map_or(DEFAULT_MAX_LINE_BYTES, |r| r.max_line_bytes());
                        if is_oversized_result_line(&prefix) {
                            let last_emitted = state
                                .decoder
                                .last_emitted_session_id()
                                .map(ToString::to_string);
                            state.lease.finish_clean(last_emitted);
                            state.done = true;
                            return Some((
                                Err(TransportError::Protocol(format!(
                                    "Claude Code result line exceeded {max_bytes} bytes ({discarded_bytes} bytes)"
                                ))),
                                state,
                            ));
                        }
                        log::warn!(
                            "dropping oversized Claude Code stdout line ({discarded_bytes} bytes, cap {max_bytes} bytes)",
                        );
                    }
                    Ok(LineRead::Eof) => {
                        let was_closed = state.lease.pool.is_closed(state.lease.key);
                        let ctl = Arc::clone(&state.lease.ctl);
                        state.lease.finish_dead();
                        state.done = true;
                        let err = if was_closed {
                            TransportError::Cancelled
                        } else {
                            ctl.collect_exit().await
                        };
                        return Some((Err(err), state));
                    }
                    Ok(LineRead::Line(raw)) => match state.decoder.decode_line(&raw) {
                        Ok(DecodedLine::Continue { events, session_id }) => {
                            if let Some(id) = session_id {
                                state.lease.note_session_id(&id);
                                state.lease.pool.set_external_id(state.lease.key, id);
                            }
                            state.pending_events.extend(events);
                        }
                        Ok(DecodedLine::TurnFinished { events, session_id }) => {
                            if let Some(id) = session_id {
                                state.lease.note_session_id(&id);
                                state.lease.pool.set_external_id(state.lease.key, id);
                            }
                            let last_emitted = state
                                .decoder
                                .last_emitted_session_id()
                                .map(ToString::to_string);
                            state.lease.finish_clean(last_emitted);
                            state.pending_events.extend(events);
                            state.done = true;
                        }
                        Ok(DecodedLine::TurnError {
                            events,
                            error,
                            session_id,
                        }) => {
                            if let Some(id) = session_id {
                                state.lease.note_session_id(&id);
                                state.lease.pool.set_external_id(state.lease.key, id);
                            }
                            let last_emitted = state
                                .decoder
                                .last_emitted_session_id()
                                .map(ToString::to_string);
                            state.lease.finish_clean(last_emitted);
                            state.pending_events.extend(events);
                            state.pending_error = Some(error);
                            state.done = true;
                        }
                        Err(err) => {
                            let ctl = Arc::clone(&state.lease.ctl);
                            state.lease.finish_dead();
                            ctl.kill_sync();
                            state.done = true;
                            return Some((Err(err), state));
                        }
                    },
                    Err(io_err) => {
                        let ctl = Arc::clone(&state.lease.ctl);
                        state.lease.finish_dead();
                        ctl.kill_sync();
                        state.done = true;
                        return Some((Err(TransportError::Io(io_err)), state));
                    }
                }
            }
        });

        Ok(Box::pin(stream))
    }

    async fn interrupt(&self) -> Result<(), TransportError> {
        let Some((ctl, interrupt_in_flight)) = self.pool.active_control_for_interrupt(self.key)
        else {
            return Ok(());
        };
        interrupt_in_flight.store(true, Ordering::Release);
        let (_request_id, line) = control::build_interrupt_request();
        if let Err(err) = ctl.write_line(&line).await {
            interrupt_in_flight.store(false, Ordering::Release);
            return Err(err);
        }
        Ok(())
    }

    async fn set_model(&self, model: &str, effort: Option<Effort>) -> Result<(), TransportError> {
        let checkout = loop {
            match self.pool.begin_set_model(self.key, model, effort)? {
                SetModelCheckout::WaitDrain(mut rx) => {
                    let _ = rx.wait_for(|&done| done).await;
                }
                other => break other,
            }
        };

        let mut guard = match checkout {
            SetModelCheckout::WaitDrain(_) => {
                return Err(TransportError::Protocol(
                    "unexpected drain wait state".to_string(),
                ));
            }
            SetModelCheckout::UpdatedOffline => return Ok(()),
            SetModelCheckout::Live { ctl, reader } => {
                SetModelGuard::new(Arc::clone(&self.pool), self.key, ctl, reader)
            }
        };

        let (request_id, line) = control::build_set_model_request(model).map_err(|err| {
            TransportError::Protocol(format!("failed to encode set_model request: {err}"))
        })?;

        guard.mark_dirty();
        let ctl = guard.ctl();
        ctl.write_line(&line).await?;

        let wait_resp = async {
            let Some(reader) = guard.reader_mut() else {
                return Ok(None);
            };
            loop {
                match reader.next_line().await {
                    Ok(LineRead::Oversized {
                        discarded_bytes, ..
                    }) => {
                        log::warn!(
                            "dropping oversized line ({discarded_bytes} bytes) while waiting for set_model response",
                        );
                    }
                    Ok(LineRead::Eof) => return Ok(None),
                    Ok(LineRead::Line(raw)) => {
                        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&raw) else {
                            continue;
                        };
                        if let Some(resp) = control::parse_control_response(&value) {
                            match resp {
                                ControlResponse::Success { request_id: id } if id == request_id => {
                                    return Ok(Some(Ok(())));
                                }
                                ControlResponse::Error {
                                    request_id: id,
                                    message,
                                } if id == request_id => {
                                    return Ok(Some(Err(message)));
                                }
                                ControlResponse::Success { .. } | ControlResponse::Error { .. } => {
                                }
                            }
                        }
                    }
                    Err(err) => return Err(err),
                }
            }
        };

        match tokio::time::timeout(SET_MODEL_TIMEOUT, wait_resp).await {
            Ok(Ok(Some(Ok(())))) => {
                guard.finish_clean(Some(model.to_string()));
                Ok(())
            }
            Ok(Ok(Some(Err(message)))) => {
                log::debug!("Claude Code rejected set_model control request: {message}");
                guard.finish_clean(None);
                Err(TransportError::Unsupported(
                    "Claude Code rejected set_model control request",
                ))
            }
            Ok(Ok(None)) => {
                guard.finish_dead(false);
                let exited = ctl.collect_exit().await;
                Err(exited)
            }
            Ok(Err(io_err)) => {
                guard.finish_dead(true);
                Err(TransportError::Io(io_err))
            }
            Err(_) => {
                log::warn!("Claude Code set_model control response timed out");
                guard.finish_dead(true);
                Err(TransportError::Unsupported(
                    "Claude Code did not acknowledge set_model",
                ))
            }
        }
    }

    async fn close(&self) {
        let (ctl, files) = self.pool.take_for_close(self.key);
        if let Some(ctl) = ctl {
            ctl.shutdown_graceful(CLOSE_GRACE).await;
        }
        if let Some(files) = files {
            files.cleanup();
        }
    }
}

struct TurnStreamState {
    lease: TurnLease,
    decoder: EventDecoder,
    pending_events: VecDeque<TransportEvent>,
    pending_error: Option<TransportError>,
    done: bool,
}
