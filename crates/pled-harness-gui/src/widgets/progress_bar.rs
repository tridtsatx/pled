//! A thin determinate progress bar. Static: it draws the fraction it is given
//! and nothing else, so it asks for no frame of its own; a parent re-renders it
//! only when the number it shows changes.

use gpui::prelude::*;
use gpui::{App, Div, Pixels, div, px, relative};

use crate::theme::ActiveTheme as _;

/// Height of the bar in the rail.
pub const THIN_BAR_HEIGHT: Pixels = px(3.0);

/// Fill share of a bar at `fraction` (0..=1): clamped, and a started bar never
/// vanishes into the track. `None` draws no fill at all.
pub fn fill_share(fraction: f32) -> Option<f32> {
    if !fraction.is_finite() || fraction <= 0.0 {
        return None;
    }
    Some(fraction.clamp(0.02, 1.0))
}

/// The bar, full width of its parent.
pub fn progress_bar(fraction: f32, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .w_full()
        .h(THIN_BAR_HEIGHT)
        .rounded(theme.radii.xs)
        .bg(theme.line)
        .overflow_hidden()
        .when_some(fill_share(fraction), |track, share| {
            track.child(div().h_full().w(relative(share)).bg(theme.accent))
        })
}

#[cfg(test)]
#[path = "progress_bar_tests.rs"]
mod progress_bar_tests;
