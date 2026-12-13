//! Where Pled Harness's UI sits inside its window.
//!
//! The standalone app fills its window, so the window's viewport is the UI's frame. An embedded
//! [`HarnessPanel`](crate::embed::HarnessPanel) fills only the part of the host window the host
//! gave it, and everything that sizes or places itself by the "viewport" (modal widths, docking
//! thresholds, popover clamping, the rail resize handle) must use that part instead. The panel
//! records its measured bounds here, per window; with nothing recorded the frame is the whole
//! window.
//!
//! One panel per window is assumed: two panels in one window share the record of the one that
//! was laid out last.

use std::collections::HashMap;

use gpui::{App, Bounds, Global, Pixels, Size, Window, WindowId, point, px};

/// Measured panel bounds in window coordinates, per window with an embedded panel.
#[derive(Default)]
struct Frames(HashMap<WindowId, Bounds<Pixels>>);

impl Global for Frames {}

/// The region of `window` (window coordinates) that Pled Harness's UI occupies.
pub fn bounds(window: &Window, cx: &App) -> Bounds<Pixels> {
    cx.try_global::<Frames>()
        .and_then(|frames| frames.0.get(&window.window_handle().window_id()).copied())
        .unwrap_or_else(|| Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()))
}

/// The size of [`bounds`].
pub fn size(window: &Window, cx: &App) -> Size<Pixels> {
    bounds(window, cx).size
}

/// Records the panel's measured `bounds` in `window`; `true` when they differ from the record.
pub(crate) fn set(window: WindowId, bounds: Bounds<Pixels>, cx: &mut App) -> bool {
    let frames = cx.default_global::<Frames>();
    frames.0.insert(window, bounds) != Some(bounds)
}

/// Forgets the record of `window` (its panel is gone).
pub(crate) fn clear(window: WindowId, cx: &mut App) {
    if cx.has_global::<Frames>() {
        cx.global_mut::<Frames>().0.remove(&window);
    }
}

/// Whether a panel has measured itself in `window` yet.
pub(crate) fn is_measured(window: WindowId, cx: &App) -> bool {
    cx.try_global::<Frames>()
        .is_some_and(|frames| frames.0.contains_key(&window))
}

#[cfg(test)]
#[path = "frame_tests.rs"]
mod frame_tests;
