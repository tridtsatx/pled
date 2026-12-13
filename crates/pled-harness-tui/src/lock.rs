//! Terminal rendering of the notice-lock badge (`alt+l`).
//!
//! The UI-agnostic [`LockView`] and [`LockBadge`] types live in
//! `pled_harness_app::lock`; this module re-exports them and renders ratatui spans.

use ratatui::text::Span;

mod badge;

pub use badge::{badge_spans, badge_style};
pub use pled_harness_app::lock::{LockBadge, LockView};

#[cfg(test)]
#[path = "lock_tests.rs"]
mod lock_tests;

/// The badge as spans for the footer's right side; empty when there is
/// nothing to show.
pub fn footer_spans(view: &LockView, theme: &pled_harness_render::Theme) -> Vec<Span<'static>> {
    view.badge()
        .map_or_else(Vec::new, |badge| badge_spans(badge, theme))
}
