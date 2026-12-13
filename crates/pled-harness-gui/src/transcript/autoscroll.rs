//! Edge autoscroll while a text selection is dragged: holding the pointer above or below the
//! transcript scrolls it toward the pointer, proportionally to how far past the edge it is.
//!
//! The 30 fps timer exists only while the mouse button is held on a selection; it ends on
//! release. The selection head follows the content in the message view's paint
//! (`follow_pointer_while_dragging`), so a still pointer keeps extending it as text scrolls by.

use std::time::{Duration, Instant};

use gpui::{Context, Window, px};

use crate::widgets::autoscroll::{edge_scroll_velocity, frame_scroll_delta};

use super::view::TranscriptView;

/// Frame interval of the autoscroll (30 fps).
const AUTOSCROLL_FRAME: Duration = Duration::from_millis(33);

impl TranscriptView {
    /// A message view started or ended a drag selection.
    pub(super) fn on_selection_drag(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.selection_drag != active {
            self.selection_drag = active;
            // A repaint starts the frame timer (`ensure_drag_autoscroll`).
            cx.notify();
        }
    }

    /// Starts the frame timer while a selection drag runs and none is ticking yet.
    pub(super) fn ensure_drag_autoscroll(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.selection_drag || self.autoscroll_ticking {
            return;
        }
        self.autoscroll_ticking = true;
        cx.spawn_in(window, async move |this, cx| {
            let mut last = Instant::now();
            loop {
                cx.background_executor().timer(AUTOSCROLL_FRAME).await;
                let now = Instant::now();
                let dt = now.saturating_duration_since(last);
                last = now;
                let more = this
                    .update_in(cx, |this, window, cx| this.autoscroll_frame(dt, window, cx))
                    .unwrap_or(false);
                if !more {
                    break;
                }
            }
        })
        .detach();
    }

    /// One frame: scrolls toward a pointer held past the viewport edge. Returns `true` while
    /// the drag goes on.
    fn autoscroll_frame(&mut self, dt: Duration, window: &Window, cx: &mut Context<Self>) -> bool {
        if !self.selection_drag {
            self.autoscroll_ticking = false;
            return false;
        }
        let viewport = self.list_state.viewport_bounds();
        let velocity = edge_scroll_velocity(
            f32::from(window.mouse_position().y),
            f32::from(viewport.top()),
            f32::from(viewport.bottom()),
        );
        if velocity != 0.0 {
            self.list_state
                .scroll_by(px(frame_scroll_delta(velocity, dt)));
            // The repaint re-resolves the selection head under the pointer.
            cx.notify();
        }
        true
    }
}
