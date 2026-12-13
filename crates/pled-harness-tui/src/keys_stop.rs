//! Stopping work from the keyboard: the `ctrl+c` ladder and double Esc.
//!
//! Double Esc stops the turn (redesign §9). Esc keeps peeling layers; once
//! there is nothing left to peel and the main turn is live, the first Esc
//! arms the hint row (`[ esc ] again to stop the turn   ctrl+c stop all`), a
//! second one inside [`ESC_WINDOW`] sends `Interrupt`, and another Esc pair
//! starting inside [`STOP_ALL_WINDOW`] of that sends `InterruptAll`. The draft
//! is never touched.
//!
//! No idle timer: the state carries its own deadline, which the event loop's
//! one-shot wakeup (`app::wakeups::esc_expiry`, armed only while a state is
//! held, at most 2 s after a key) uses to drop it and redraw. Key handling
//! re-checks the deadline against the key's own instant, so a late wakeup can
//! never stretch a window.

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use pled_harness_types::Request;

use crate::keys::Action;
use crate::state::{AppState, Focus, Overlay};

#[cfg(test)]
#[path = "keys_stop_tests.rs"]
mod keys_stop_tests;

/// The second Esc of a pair must land within this of the first.
pub const ESC_WINDOW: Duration = Duration::from_millis(500);
/// After `Interrupt`, an Esc pair starting within this escalates to `InterruptAll`.
pub const STOP_ALL_WINDOW: Duration = Duration::from_secs(2);

/// Where the double-Esc ladder stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscStop {
    /// One Esc on a live turn: the hint row offers the stop.
    Armed { at: Instant },
    /// The pair sent `Interrupt`: another pair now stops everything.
    Stopped { at: Instant },
    /// First Esc of that second pair: the next one sends `InterruptAll`.
    ArmedAll { at: Instant },
}

impl EscStop {
    /// When this state lapses on its own.
    pub fn deadline(self) -> Instant {
        match self {
            Self::Armed { at } | Self::ArmedAll { at } => at + ESC_WINDOW,
            Self::Stopped { at } => at + STOP_ALL_WINDOW,
        }
    }

    /// The message key of what the hint row says the next Esc does; `None` while nothing is
    /// armed.
    pub fn hint_key(self) -> Option<&'static str> {
        match self {
            Self::Armed { .. } => Some(pled_harness_i18n::key!("tui-footer-esc-turn")),
            Self::ArmedAll { .. } => Some(pled_harness_i18n::key!("tui-footer-esc-all")),
            Self::Stopped { .. } => None,
        }
    }
}

/// The ladder state still in force at `now`.
pub fn live(state: &AppState, now: Instant) -> Option<EscStop> {
    state.esc_stop.filter(|s| now < s.deadline())
}

/// Whether the hint row is up at `now` — `ctrl+c` then means what the hint
/// says it means: stop all.
pub fn hint_armed(state: &AppState, now: Instant) -> bool {
    live(state, now).is_some_and(|s| s.hint_key().is_some())
}

/// Every key but the Esc itself (and bare modifiers, which kitty reports as
/// keys) breaks a pair: Esc, a letter, Esc is not a double Esc.
pub fn reset_on_other_key(state: &mut AppState, key: KeyEvent, is_cancel: bool) {
    if !is_cancel && !matches!(key.code, KeyCode::Modifier(_)) {
        state.esc_stop = None;
    }
}

/// Esc with nothing left to peel. A held Esc (auto-repeat) is not a double
/// press, so a repeat never advances the ladder.
pub fn on_unpeeled_esc(state: &mut AppState, key: KeyEvent, now: Instant) -> Vec<Action> {
    if matches!(key.kind, KeyEventKind::Repeat) {
        return vec![];
    }
    let others_live = state.rail.live_agents().next().is_some();
    let (next, actions) = match live(state, now) {
        Some(EscStop::Armed { .. }) if state.turn_active => {
            // Optimistic, like ctrl+c: the line stops now, not when TurnEnded lands.
            state.turn_active = false;
            (
                Some(EscStop::Stopped { at: now }),
                vec![Action::Send(Request::Interrupt)],
            )
        }
        Some(EscStop::ArmedAll { .. }) => (None, vec![Action::Send(Request::InterruptAll)]),
        Some(EscStop::Stopped { .. }) if state.turn_active || others_live => {
            (Some(EscStop::ArmedAll { at: now }), vec![])
        }
        Some(EscStop::Armed { .. } | EscStop::Stopped { .. }) | None => {
            let armed = state.turn_active.then_some(EscStop::Armed { at: now });
            (armed, vec![])
        }
    };
    state.esc_stop = next;
    state.dirty = true;
    actions
}

/// `ctrl+c` outside the menu and the search, which close themselves.
/// `esc_hint_up`: the double-Esc hint was showing when the key landed.
pub fn on_ctrl_c(state: &mut AppState, now: Instant, esc_hint_up: bool) -> Vec<Action> {
    // Any other overlay is closed by ctrl+c the way its own cancel closes
    // it — never an interrupt or a cleared draft behind it (audit #3).
    // A question stays on the ladder: interrupting while asked is wanted.
    if let Focus::Overlay(overlay) = &state.focus
        && !matches!(overlay, Overlay::QuestionPicker)
    {
        crate::keys_picker::close_overlay(state);
        return vec![];
    }
    if let Some(cancel_tx) = state.running_bash.take() {
        let _ = cancel_tx.send(());
        return vec![];
    }
    // The double-Esc hint offers `ctrl+c stop all`: honour it, draft kept.
    if esc_hint_up {
        state.esc_stop = None;
        state.ctrl_c_at = Some(now);
        state.turn_active = false;
        return vec![Action::Send(Request::InterruptAll)];
    }
    if !state.input.is_empty() {
        state.input.text.clear();
        state.input.cursor = 0;
        state.input.vert_goal = None;
        state.input.history_index = None;
        state.input.draft.clear();
        state.ctrl_c_at = None;
        return vec![];
    }
    // Staged escalation (spec §2): while anything is still live, the first
    // press interrupts — the main turn via Interrupt, subagent-only work via
    // InterruptAll. A second press inside the 2 s window while something is
    // still live escalates to InterruptAll (idempotent, safe to repeat).
    // Double-tap exits only once nothing is running.
    let subs_live = state.rail.live_agents().next().is_some();
    if state.turn_active || subs_live {
        let in_window = state
            .ctrl_c_at
            .is_some_and(|prev| now.saturating_duration_since(prev) <= Duration::from_secs(2));
        let req = if in_window || !state.turn_active {
            Request::InterruptAll
        } else {
            Request::Interrupt
        };
        state.ctrl_c_at = Some(now);
        // Optimistic: the spinner stops now rather than when TurnEnded lands.
        state.turn_active = false;
        return vec![Action::Send(req)];
    }
    if let Some(prev) = state.ctrl_c_at
        && now.saturating_duration_since(prev) <= Duration::from_secs(2)
    {
        state.quit = true;
        return vec![Action::Quit];
    }
    state.ctrl_c_at = Some(now);
    vec![]
}
