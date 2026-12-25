//! Stepping the effort and permission-mode chips with the mouse wheel: the ladders the wheel
//! walks (clamped at the ends, never wrapping) and the bookkeeping that lets quick notches build
//! on each other while the daemon has not yet confirmed the previous one.

use gpui::Context;
use pled_harness_types::{Effort, Mode};

use crate::composer::WheelStep;

use super::AppModel;

/// Levels the wheel may reach, low to high: `Mode::CYCLE` without `Bypass`, which is too
/// dangerous to land on by accident (click or shortcut reach it; the wheel can leave it).
const WHEEL_MODES: [Mode; 3] = [Mode::Build, Mode::Auto, Mode::Plan];

/// What the wheel last asked for, kept until the daemon confirms it.
#[derive(Debug, Default)]
pub struct PendingSteps {
    effort: Option<Effort>,
    mode: Option<Mode>,
}

/// The effort one `step` away from `current` on `ladder` (low to high), or `None` at an end or
/// when the model has no levels. A `current` off the ladder counts as its nearest level.
pub fn step_effort(ladder: &[Effort], current: Effort, step: WheelStep) -> Option<Effort> {
    let at = current.clamp_to(ladder)?;
    let idx = ladder.iter().position(|e| *e == at)?;
    let next = *ladder.get(shift(idx, step)?)?;
    (next != current).then_some(next)
}

/// The mode one `step` away from `current`, or `None` at an end. Never steps into `Bypass`.
pub fn step_mode(current: Mode, step: WheelStep) -> Option<Mode> {
    let next = match (current, step) {
        (Mode::Bypass, WheelStep::Prev) => Mode::Plan,
        (Mode::Bypass, WheelStep::Next) => return None,
        (_, _) => {
            let idx = WHEEL_MODES.iter().position(|m| *m == current)?;
            *WHEEL_MODES.get(shift(idx, step)?)?
        }
    };
    (next != current).then_some(next)
}

fn shift(idx: usize, step: WheelStep) -> Option<usize> {
    match step {
        WheelStep::Next => idx.checked_add(1),
        WheelStep::Prev => idx.checked_sub(1),
    }
}

impl AppModel {
    /// Steps the reasoning effort one level along the current model's ladder.
    pub fn step_effort(&mut self, step: WheelStep, cx: &mut Context<Self>) {
        if self.is_beginner_mode() {
            return;
        }
        let confirmed = self.core.effort();
        let base = if self.core.session.settings_in_flight > 0 {
            self.step_pending.effort.unwrap_or(confirmed)
        } else {
            confirmed
        };
        let ladder = self
            .core
            .supported_efforts()
            .map_or_else(|| Effort::ALL.to_vec(), <[Effort]>::to_vec);
        if let Some(next) = step_effort(&ladder, base, step) {
            self.step_pending.effort = Some(next);
            self.set_effort(next, cx);
        }
    }

    /// Steps the permission mode one level (`Build`, `Auto`, `Plan`; leaves `Bypass`, never enters it).
    pub fn step_mode(&mut self, step: WheelStep, cx: &mut Context<Self>) {
        let confirmed = self.core.mode();
        let base = if self.core.session.settings_in_flight > 0 {
            self.step_pending.mode.unwrap_or(confirmed)
        } else {
            confirmed
        };
        if let Some(next) = step_mode(base, step) {
            self.step_pending.mode = Some(next);
            self.set_mode(next, cx);
        }
    }
}

#[cfg(test)]
#[path = "stepping_tests.rs"]
mod stepping_tests;
