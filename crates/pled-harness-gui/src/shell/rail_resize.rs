//! Drag-to-resize handles on the Activity rail's columns (Zed dock style): one on the left edge
//! of the rail, one on the left edge of its detail column when that docks beside it. Drag
//! moves update the in-memory width, the drop persists it to `gui_prefs.json`, double-click
//! resets. No timers: work happens only on drag/mouse events.

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, DragMoveEvent, Empty, MouseButton, MouseDownEvent, MouseUpEvent, Window,
    div, px,
};

use super::layout::{RAIL_DEFAULT_W_PX, RAIL_DETAIL_DEFAULT_W_PX, clamp_rail_width, rail_room};
use super::root::Shell;

/// Hit-area width of a resize handle, centered on the column's left border.
const HANDLE_W_PX: f32 = 6.0;

/// Drag payload for the rail's resize handle.
#[derive(Clone, Copy, Debug)]
pub(super) struct RailResizeDrag;

/// Drag payload for the detail column's resize handle.
#[derive(Clone, Copy, Debug)]
pub(super) struct DetailResizeDrag;

/// Raw rail width requested by a pointer at `pointer_x` when the rail's left edge is where
/// the pointer is and the columns end flush with the window's right edge; `detail_w` is the
/// width of the detail column beside it, if there is one.
pub fn rail_width_from_pointer(viewport_w: f32, pointer_x: f32, detail_w: Option<f32>) -> f32 {
    viewport_w - pointer_x - detail_w.unwrap_or(0.0)
}

/// Raw detail column width requested by a pointer at `pointer_x` (its left edge), the column
/// ending flush with the window's right edge.
pub fn detail_width_from_pointer(viewport_w: f32, pointer_x: f32) -> f32 {
    viewport_w - pointer_x
}

impl Shell {
    /// Wraps the docked rail (or the overview, beside a detail column) so a col-resize hit
    /// area sits over its left border.
    pub(super) fn wrap_rail_with_resize_handle(
        &self,
        rail: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let handle = self.resize_handle(
            "shell-rail-resize-handle",
            RailResizeDrag,
            Self::reset_rail_width,
            Self::on_rail_resize_drop,
            cx,
        );
        wrap(rail, handle)
    }

    /// Wraps the detail column docked beside the overview, with its own handle.
    pub(super) fn wrap_detail_with_resize_handle(
        &self,
        detail: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let handle = self.resize_handle(
            "shell-rail-detail-resize-handle",
            DetailResizeDrag,
            Self::reset_detail_width,
            Self::on_detail_resize_drop,
            cx,
        );
        wrap(detail, handle)
    }

    /// A col-resize hit area for the drag `payload`; a double-click runs `reset`, a drop
    /// anywhere runs `on_drop` (the handle occludes the root, so a drop released over it lands
    /// here; the root listens for the others).
    fn resize_handle<T: 'static>(
        &self,
        id: &'static str,
        payload: T,
        reset: fn(&mut Self, &mut Context<Self>),
        on_drop: fn(&mut Self, &T, &mut Window, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .absolute()
            .top_0()
            .left(px(-HANDLE_W_PX / 2.0))
            .h_full()
            .w(px(HANDLE_W_PX))
            .cursor_col_resize()
            .occlude()
            .on_drag(payload, |_, _, _, cx| cx.new(|_| Empty))
            .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseUpEvent, _, cx| {
                    if e.click_count == 2 {
                        reset(this, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .on_drop(cx.listener(on_drop))
            .into_any_element()
    }

    /// Root-level drag-move listener: recomputes the rail width from the pointer.
    pub(super) fn on_rail_resize_move(
        &mut self,
        e: &DragMoveEvent<RailResizeDrag>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let layout = self.dock_layout(window, cx);
        let (viewport_w, pointer_x) = pointer_in_frame(e.event.position.x, window, cx);
        let detail_w = layout.rail_split.then_some(layout.rail_detail_w);
        let raw = rail_width_from_pointer(viewport_w, pointer_x, detail_w);
        // The detail beside the rail keeps its width out of the room the center leaves.
        let room = rail_room(viewport_w, layout.sidebar_docked) - detail_w.unwrap_or(0.0);
        let next = clamp_rail_width(raw, room);
        if next != self.rail_w_pref {
            self.rail_w_pref = next;
            cx.notify();
        }
    }

    /// Root-level drag-move listener: recomputes the detail column's width from the pointer.
    pub(super) fn on_detail_resize_move(
        &mut self,
        e: &DragMoveEvent<DetailResizeDrag>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let layout = self.dock_layout(window, cx);
        let (viewport_w, pointer_x) = pointer_in_frame(e.event.position.x, window, cx);
        let raw = detail_width_from_pointer(viewport_w, pointer_x);
        let room = rail_room(viewport_w, layout.sidebar_docked) - layout.rail_w;
        let next = clamp_rail_width(raw, room);
        if next != self.rail_detail_w_pref {
            self.rail_detail_w_pref = next;
            cx.notify();
        }
    }

    /// Drag finished: persist the chosen width once.
    pub(super) fn on_rail_resize_drop(
        &mut self,
        _: &RailResizeDrag,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let width = self.rail_w_pref;
        self.app.read(cx).persist_rail_width(Some(width));
    }

    pub(super) fn on_detail_resize_drop(
        &mut self,
        _: &DetailResizeDrag,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let width = self.rail_detail_w_pref;
        self.app.read(cx).persist_rail_detail_width(Some(width));
    }

    fn reset_rail_width(&mut self, cx: &mut Context<Self>) {
        self.rail_w_pref = RAIL_DEFAULT_W_PX;
        self.app.read(cx).persist_rail_width(None);
        cx.notify();
    }

    fn reset_detail_width(&mut self, cx: &mut Context<Self>) {
        self.rail_detail_w_pref = RAIL_DETAIL_DEFAULT_W_PX;
        self.app.read(cx).persist_rail_detail_width(None);
        cx.notify();
    }
}

/// A column with its resize handle over its left border.
fn wrap(column: AnyElement, handle: AnyElement) -> AnyElement {
    div()
        .relative()
        .h_full()
        .flex_shrink_0()
        .child(column)
        .child(handle)
        .into_any_element()
}

/// `(frame width, pointer x)` in the UI's frame (see `crate::frame`).
fn pointer_in_frame(x: gpui::Pixels, window: &Window, cx: &gpui::App) -> (f32, f32) {
    let frame = crate::frame::bounds(window, cx);
    (f32::from(frame.size.width), f32::from(x - frame.origin.x))
}
