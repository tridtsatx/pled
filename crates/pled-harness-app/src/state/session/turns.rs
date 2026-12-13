//! Turn lifecycle fences and reconciliation with daemon snapshots.

use std::time::Instant;

use pled_harness_types::{AgentStatus, TurnId};

use super::{SessionState, TurnEndMatch};
use crate::state::transcript::TranscriptRender;

impl<T: TranscriptRender, D> SessionState<T, D> {
    fn advance_turn_generation(&mut self) {
        loop {
            self.turn_generation = self.turn_generation.wrapping_add(1);
            if self.turn_generation != 0 {
                return;
            }
        }
    }

    fn mark_turn_cycle_observed(&mut self) {
        self.advance_turn_generation();
        self.turn_cycle_observed = true;
        if self.resync_from_prompt {
            self.resync_from_prompt = false;
            self.resync_want = false;
        }
        if self.user_msgs_in_flight == 0 {
            self.turn_boundary_pending = false;
        }
    }

    pub fn observe_main_agent_status(&mut self, status: AgentStatus, now: Instant) {
        if status.is_active() {
            self.last_turn_started = None;
            if self.active_turn.is_none() {
                self.observe_turn_started_for(None);
            } else {
                self.turn_active = true;
            }
            if self.turn_started_at.is_none() {
                self.turn_started_at = Some(now);
            }
        } else {
            if self.turn_active {
                if let Some(turn) = self.active_turn.clone() {
                    self.observe_turn_end(&turn);
                } else {
                    self.observe_turn_ended();
                }
            }
            if let Some(started) = self.turn_started_at.take() {
                // Keep the start instant until `Event::TurnEnded` consumes it so a prior
                // `AgentUpdated(Idle)` does not erase the real turn duration.
                self.last_turn_started = Some((self.terminal_turn.clone(), started));
            }
        }
        let turn_active = self.turn_active;
        self.rail.update_idle(turn_active, now);
    }

    pub(crate) fn take_turn_started_for(&mut self, turn: &TurnId) -> Option<Instant> {
        if let Some(started) = self.turn_started_at.take() {
            self.last_turn_started = None;
            return Some(started);
        }
        let matches = self
            .last_turn_started
            .as_ref()
            .is_some_and(|(id, _)| id.as_ref() == Some(turn) || id.is_none());
        if matches {
            self.last_turn_started.take().map(|(_, started)| started)
        } else {
            None
        }
    }

    pub fn observe_turn_started(&mut self) {
        self.observe_turn_started_for(None);
    }

    pub fn observe_turn_started_for(&mut self, turn: Option<&TurnId>) -> bool {
        if turn.is_some_and(|turn| self.active_turn.as_ref() == Some(turn)) && self.turn_active {
            return false;
        }
        if turn.is_some_and(|turn| self.terminal_turn.as_ref() == Some(turn)) {
            return false;
        }
        if turn.is_none() && self.turn_active {
            return false;
        }
        self.last_turn_started = None;
        self.active_turn = turn.cloned();
        self.terminal_turn_unknown = false;
        self.turn_active = true;
        self.advance_turn_generation();
        self.turn_cycle_observed = false;
        if self.resync_from_prompt {
            self.resync_from_prompt = false;
            self.resync_want = false;
        }
        true
    }

    pub fn observe_turn_ended(&mut self) {
        self.active_turn = None;
        self.terminal_turn = None;
        self.terminal_turn_unknown = true;
        self.turn_active = false;
        self.mark_turn_cycle_observed();
    }

    pub(crate) fn observe_turn_end(&mut self, turn: &TurnId) -> TurnEndMatch {
        let disposition = if self.active_turn.as_ref() == Some(turn)
            || self.active_turn.is_none() && self.turn_active
        {
            TurnEndMatch::Current
        } else if self.active_turn.is_none()
            && (self.terminal_turn.as_ref() == Some(turn)
                || self.terminal_turn_unknown && !self.turn_active)
        {
            TurnEndMatch::Duplicate
        } else {
            TurnEndMatch::Stale
        };
        if disposition == TurnEndMatch::Current {
            self.active_turn = None;
            self.terminal_turn = Some(turn.clone());
            self.terminal_turn_unknown = false;
            self.turn_active = false;
            self.mark_turn_cycle_observed();
        } else if disposition == TurnEndMatch::Duplicate {
            self.terminal_turn_unknown = false;
        }
        disposition
    }

    pub fn reconcile_turn_boundary(&mut self, turn_active: bool) {
        if turn_active {
            self.turn_active = true;
            self.terminal_turn_unknown = false;
            if self.active_turn.is_none() {
                self.advance_turn_generation();
                self.turn_cycle_observed = false;
            }
            return;
        }
        if self.active_turn.is_some() {
            self.observe_turn_ended();
        } else if self.user_msgs_in_flight == 0 {
            self.turn_boundary_pending = false;
            self.turn_cycle_observed = true;
        }
    }

    pub fn reconcile_turn_fence(
        &mut self,
        turn_active: bool,
        active_turn: Option<&TurnId>,
        terminal_turn: Option<&TurnId>,
    ) {
        if turn_active {
            self.turn_active = true;
            self.terminal_turn_unknown = false;
            if let Some(turn) = active_turn {
                if self.terminal_turn.as_ref() == Some(turn) {
                    self.turn_active = false;
                    return;
                }
                if self.active_turn.as_ref() != Some(turn) {
                    self.active_turn = Some(turn.clone());
                    self.advance_turn_generation();
                    self.turn_cycle_observed = false;
                }
            } else {
                self.reconcile_turn_boundary(true);
            }
            return;
        }
        self.turn_active = false;
        self.terminal_turn_unknown = false;
        if let Some(turn) = terminal_turn {
            if self.active_turn.as_ref() == Some(turn) {
                self.observe_turn_end(turn);
            } else if self.active_turn.is_none() && self.terminal_turn.as_ref() != Some(turn) {
                self.terminal_turn = Some(turn.clone());
                self.mark_turn_cycle_observed();
            } else {
                // The daemon is idle and no turn of ours is waiting on its end
                // (the terminal turn is already known, or ours is another one
                // that ended unseen): the boundary a resync raised
                // (`fail_in_flight_user_messages`) has no cycle left to wait
                // for, so it settles here like a snapshot without a terminal.
                self.reconcile_turn_boundary(false);
            }
        } else {
            self.reconcile_turn_boundary(false);
        }
    }
}
