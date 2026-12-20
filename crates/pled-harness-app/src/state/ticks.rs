//! Activity phase and elapsed time for the main agent.

use std::time::Instant;

use pled_harness_types::{ToolStatus, TranscriptKind};

use super::transcript::TranscriptRender;
use super::{CellKind, ClientState};

impl<T: TranscriptRender, D> ClientState<T, D> {
    /// The phase the session is in right now, from what the transcript and the rail
    /// show. Pure: it reads state only, never the clock.
    pub fn current_phase(&self) -> Option<crate::state::activity::Phase> {
        use crate::state::activity::Phase;

        if self.turn_active {
            // A tool that is executing wins: that is what the session is doing,
            // whatever the model streamed before starting it.
            if let Some(title) = self
                .transcript
                .cells
                .iter()
                .rev()
                .find_map(|c| match &c.kind {
                    CellKind::Item(TranscriptKind::ToolCall { status, title, .. }) => {
                        match status {
                            ToolStatus::Running => Some(title.clone()),
                            ToolStatus::Ok
                            | ToolStatus::Error
                            | ToolStatus::Backgrounded
                            | ToolStatus::Denied => None,
                        }
                    }
                    CellKind::Item(
                        TranscriptKind::User { .. }
                        | TranscriptKind::Assistant { .. }
                        | TranscriptKind::Reasoning { .. }
                        | TranscriptKind::Notice { .. }
                        | TranscriptKind::Permission(_)
                        | TranscriptKind::Question { .. }
                        | TranscriptKind::Images { .. }
                        | TranscriptKind::Files { .. }
                        | TranscriptKind::BashCommand { .. }
                        | TranscriptKind::AgentMessage { .. },
                    )
                    | CellKind::Gap
                    | CellKind::BackgroundResult(_)
                    | CellKind::WarnBlock(_) => None,
                })
            {
                return Some(Phase::Tool(title));
            }
            // Nothing streams while the provider holds the request back.
            if let Some(wait) = &self.provider_wait {
                return Some(Phase::Waiting(wait.clone()));
            }
            let responding = self
                .transcript
                .cells
                .iter()
                .rev()
                .find_map(|c| match &c.kind {
                    CellKind::Item(TranscriptKind::Assistant { complete, .. }) => Some(!complete),
                    CellKind::Item(
                        TranscriptKind::Reasoning { .. } | TranscriptKind::ToolCall { .. },
                    ) => Some(false),
                    CellKind::Item(
                        TranscriptKind::User { .. }
                        | TranscriptKind::Notice { .. }
                        | TranscriptKind::Permission(_)
                        | TranscriptKind::Question { .. }
                        | TranscriptKind::Images { .. }
                        | TranscriptKind::Files { .. }
                        | TranscriptKind::BashCommand { .. }
                        | TranscriptKind::AgentMessage { .. },
                    )
                    | CellKind::Gap
                    | CellKind::BackgroundResult(_)
                    | CellKind::WarnBlock(_) => None,
                })
                == Some(true);
            return Some(if responding {
                Phase::Responding
            } else {
                Phase::Thinking
            });
        }

        // The main agent is idle — plain idle, whoever else is still running.
        // Live subagents and background tasks keep their rail entries and card
        // animations; they are just not the activity line's business.
        None
    }

    /// The running turn's age at `now`, read straight off its start instant, so a
    /// redraw shows a current value without waiting for `tick_phase` (that runs
    /// per bridge message, and a quiet stream sends few). `None` while idle; with
    /// no start instant, the value of the last tick.
    pub fn turn_elapsed_at(&self, now: Instant) -> Option<u64> {
        self.turn_active.then(|| match self.turn_started_at {
            Some(started) => now.saturating_duration_since(started).as_millis() as u64,
            None => self.turn_elapsed_ms,
        })
    }

    /// Recompute the phase and keep its start instant across redraws. Returns the
    /// phase with the milliseconds it has been running.
    pub fn tick_phase(&mut self, now: Instant) -> Option<(crate::state::activity::Phase, u64)> {
        let current = self.current_phase();
        let out = match (&current, &self.phase) {
            (Some(new), Some((old, since))) if new == old => {
                let elapsed = now.saturating_duration_since(*since).as_millis() as u64;
                Some((old.clone(), elapsed))
            }
            (Some(new), _) => {
                self.phase = Some((new.clone(), now));
                Some((new.clone(), 0))
            }
            (None, _) => {
                self.phase = None;
                None
            }
        };
        let elapsed = out.as_ref().map(|(_, ms)| *ms).unwrap_or(0);
        // The turn's age, for the thinking line; the phase's age stands in
        // when the turn's start is not known.
        let turn = match (&out, self.turn_started_at) {
            (Some(_), Some(started)) => now.saturating_duration_since(started).as_millis() as u64,
            (Some(_), None) | (None, _) => elapsed,
        };
        self.phase_elapsed_ms = elapsed;
        self.turn_elapsed_ms = turn;
        out
    }
}
