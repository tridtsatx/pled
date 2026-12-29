//! Anchored reasoning-effort popover opened from the composer's effort button.
//!
//! Picking a level (click, drag, or arrow keys on the slider) sends the change and keeps
//! the popover open; only Esc or a click outside close it. The daemon confirms a new
//! effort asynchronously, so the popover shows the picked level as pending until the
//! confirmed effort catches up — otherwise the thumb would snap back mid-drag and every
//! drag move would resend the same request.

use gpui::prelude::*;
use gpui::{AnyElement, Bounds, ElementId, FontWeight, Pixels, div, px};
use pled_harness_i18n::t;
use pled_harness_types::Effort;

use crate::theme::ActiveTheme as _;
use crate::widgets::{EffortLevel, EffortSlider, Popover, PopoverAlign, PopoverSide};

use super::{UiArgCallback, UiCallback};

#[cfg(test)]
#[path = "effort_popover_tests.rs"]
mod effort_popover_tests;

const POPOVER_ID: &str = "composer-effort-popover";

/// Level picked in the open popover that the daemon has not confirmed yet. Lives only
/// while the popover renders (keyed element state), so reopening starts clean.
struct PendingEffort(Option<Effort>);

/// Drops the pending pick once the confirmed effort has caught up with it.
pub(super) fn settle_pending(confirmed: Effort, pending: Option<Effort>) -> Option<Effort> {
    pending.filter(|p| *p != confirmed)
}

/// The level the slider shows: the pending pick, else the confirmed effort.
pub(super) fn shown_effort(confirmed: Effort, pending: Option<Effort>) -> Effort {
    pending.unwrap_or(confirmed)
}

/// Whether picking `next` should send a request: only when it differs from what is shown.
pub(super) fn pick_changes(confirmed: Effort, pending: Option<Effort>, next: Effort) -> bool {
    next != shown_effort(confirmed, pending)
}

/// Renders the anchored effort popover triggered by the composer's effort button.
///
/// `on_select` must not close the popover: the slider reports on mouse-down, which is
/// also the start of a drag.
pub fn render_effort_popover(
    anchor: Bounds<Pixels>,
    current: Effort,
    supported: Option<&[Effort]>,
    on_select: UiArgCallback<Effort>,
    on_close: UiCallback,
) -> AnyElement {
    let efforts: Vec<Effort> = match supported {
        Some(list) if !list.is_empty() => list.to_vec(),
        _ => Effort::ALL.to_vec(),
    };
    let levels: Vec<EffortLevel> = efforts
        .iter()
        .map(|eff| EffortLevel::new(eff.to_string(), eff.to_string()))
        .collect();

    Popover::new(POPOVER_ID, anchor, move |window, cx| {
        let pending = window.use_keyed_state(
            (ElementId::from(POPOVER_ID), "pending-effort"),
            cx,
            |_, _| PendingEffort(None),
        );
        let stored = pending.read(cx).0;
        let settled = settle_pending(current, stored);
        if settled != stored {
            pending.update(cx, |state, _| state.0 = settled);
        }
        let shown = shown_effort(current, settled);
        let selected = efforts.iter().position(|e| *e == shown).unwrap_or(0);

        let on_pick = on_select.clone();
        let pick_state = pending.clone();
        let efforts_cb = efforts.clone();
        let slider = EffortSlider::new("composer-effort-slider", levels.clone(), selected)
            .on_change(move |idx, window, cx| {
                let Some(&eff) = efforts_cb.get(idx) else {
                    return;
                };
                if !pick_changes(current, pick_state.read(cx).0, eff) {
                    return;
                }
                pick_state.update(cx, |state, cx| {
                    state.0 = Some(eff);
                    cx.notify();
                });
                on_pick(eff, window, cx);
            });

        let theme = cx.theme();
        div()
            .w(px(320.0))
            .p(theme.spacing.s12)
            .flex()
            .flex_col()
            .gap(theme.spacing.s8)
            .font_family(theme.fonts.ui.clone())
            .child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.fg_strong)
                    .child(t!("shell-effort-popover-title")),
            )
            .child(slider)
    })
    .preferred_side(PopoverSide::Top)
    .preferred_align(PopoverAlign::End)
    .offset(px(8.0))
    .ignore_anchor_mouse_down_out(true)
    .on_close(move |window, cx| on_close(window, cx))
    .into_any_element()
}
