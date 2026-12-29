//! Thin non-hiding overlay scrollbar for `ScrollHandle` and `ListState` (no timers).

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    App, Axis, BorderStyle, Bounds, DispatchPhase, Edges, Element, ElementId, GlobalElementId,
    Hitbox, HitboxBehavior, InspectorElementId, LayoutId, Length, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Position, Size, Style, Window, point, px, quad,
    transparent_black,
};

use crate::theme::ActiveTheme as _;

pub use super::scrollbar_math::{
    ScrollAxes, Scrollable, ThumbGeometry, compute_scroll_offset_from_pointer,
    compute_thumb_geometry,
};

#[derive(Clone, Copy, Debug, PartialEq)]
struct DragSession {
    axis: Axis,
    grab_offset: f32,
    track_origin: f32,
    track_len: f32,
    thumb_len: f32,
    max_scroll: f32,
}

#[derive(Clone, Default)]
struct ScrollbarInteraction {
    hovered_axis: Option<Axis>,
    dragging: Option<DragSession>,
}

struct ScrollbarSharedState(Rc<RefCell<ScrollbarInteraction>>);

impl Default for ScrollbarSharedState {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(ScrollbarInteraction::default())))
    }
}

#[derive(Clone)]
struct AxisBarLayout {
    axis: Axis,
    track_bounds: Bounds<Pixels>,
    thumb_bounds_rest: Bounds<Pixels>,
    thumb_bounds_active: Bounds<Pixels>,
    geometry: ThumbGeometry,
    max_scroll: f32,
    hitbox: Hitbox,
}

/// Prepaint state persisted into paint.
pub struct ScrollbarPrepaint {
    shared: Rc<RefCell<ScrollbarInteraction>>,
    vertical: Option<AxisBarLayout>,
    horizontal: Option<AxisBarLayout>,
}

/// Thin permanently visible overlay scrollbar for `ScrollHandle` or `ListState`.
pub struct Scrollbar {
    id: ElementId,
    axes: ScrollAxes,
    scrollable: Scrollable,
    track_thickness: Pixels,
    min_thumb_len: Pixels,
}

impl Scrollbar {
    /// Creates a scrollbar overlay bound to `scrollable` along `axes`.
    pub fn new(
        id: impl Into<ElementId>,
        axes: ScrollAxes,
        scrollable: impl Into<Scrollable>,
    ) -> Self {
        Self {
            id: id.into(),
            axes,
            scrollable: scrollable.into(),
            track_thickness: px(8.0),
            min_thumb_len: px(20.0),
        }
    }

    /// Creates a vertical-only thin scrollbar overlay.
    pub fn vertical(id: impl Into<ElementId>, scrollable: impl Into<Scrollable>) -> Self {
        Self::new(id, ScrollAxes::Vertical, scrollable)
    }

    /// Creates a horizontal-only thin scrollbar overlay.
    pub fn horizontal(id: impl Into<ElementId>, scrollable: impl Into<Scrollable>) -> Self {
        Self::new(id, ScrollAxes::Horizontal, scrollable)
    }

    /// Creates vertical and horizontal thin scrollbar overlays.
    pub fn both(id: impl Into<ElementId>, scrollable: impl Into<Scrollable>) -> Self {
        Self::new(id, ScrollAxes::Both, scrollable)
    }

    /// Sets the interactive hit-track thickness in pixels (defaults to 8 px).
    pub fn track_thickness(mut self, thickness: Pixels) -> Self {
        self.track_thickness = thickness;
        self
    }

    /// Sets the minimum draggable thumb length in pixels (defaults to 20 px).
    pub fn min_thumb_len(mut self, len: Pixels) -> Self {
        self.min_thumb_len = len;
        self
    }
}

fn axis_bounds(
    axis: Axis,
    origin_main: f32,
    origin_cross: f32,
    main_len: f32,
    cross_len: f32,
) -> Bounds<Pixels> {
    match axis {
        Axis::Vertical => Bounds {
            origin: point(px(origin_cross), px(origin_main)),
            size: Size {
                width: px(cross_len),
                height: px(main_len),
            },
        },
        Axis::Horizontal => Bounds {
            origin: point(px(origin_main), px(origin_cross)),
            size: Size {
                width: px(main_len),
                height: px(cross_len),
            },
        },
    }
}

struct AxisLayoutInput {
    bounds: Bounds<Pixels>,
    track_thickness: f32,
    corner_gap: f32,
    viewport_size: Size<Pixels>,
    max_offset: Point<Pixels>,
    offset: Point<Pixels>,
    min_thumb_len: f32,
}

fn build_axis_layout(
    axis: Axis,
    input: &AxisLayoutInput,
    window: &mut Window,
) -> Option<AxisBarLayout> {
    let AxisLayoutInput {
        bounds,
        track_thickness,
        corner_gap,
        viewport_size,
        max_offset,
        offset,
        min_thumb_len,
    } = *input;
    let (main_origin, cross_origin, main_total, cross_total, vp_main, max_main, cur_neg) =
        match axis {
            Axis::Vertical => (
                f32::from(bounds.origin.y),
                f32::from(bounds.origin.x),
                f32::from(bounds.size.height),
                f32::from(bounds.size.width),
                f32::from(viewport_size.height),
                f32::from(max_offset.y),
                f32::from(offset.y),
            ),
            Axis::Horizontal => (
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
                f32::from(viewport_size.width),
                f32::from(max_offset.x),
                f32::from(offset.x),
            ),
        };

    let track_len = (main_total - corner_gap).max(0.0);
    let geom = compute_thumb_geometry(track_len, vp_main, max_main, cur_neg, min_thumb_len)?;

    let track_cross = cross_origin + (cross_total - track_thickness).max(0.0);
    let track_bounds = axis_bounds(axis, main_origin, track_cross, track_len, track_thickness);

    let rest_inset = 2.0_f32.min(track_thickness * 0.25);
    let active_inset = 1.5_f32.min(track_thickness * 0.25);
    let thumb_bounds_rest = axis_bounds(
        axis,
        main_origin + geom.thumb_start,
        track_cross + rest_inset,
        geom.thumb_len,
        (track_thickness - rest_inset * 2.0).max(2.0),
    );
    let thumb_bounds_active = axis_bounds(
        axis,
        main_origin + geom.thumb_start,
        track_cross + active_inset,
        geom.thumb_len,
        (track_thickness - active_inset * 2.0).max(2.0),
    );
    let hitbox = window.insert_hitbox(track_bounds, HitboxBehavior::Normal);

    Some(AxisBarLayout {
        axis,
        track_bounds,
        thumb_bounds_rest,
        thumb_bounds_active,
        geometry: geom,
        max_scroll: max_main,
        hitbox,
    })
}

fn axis_coord(point: Point<Pixels>, axis: Axis) -> f32 {
    match axis {
        Axis::Vertical => f32::from(point.y),
        Axis::Horizontal => f32::from(point.x),
    }
}

fn apply_axis_scroll(scrollable: &Scrollable, axis: Axis, positive_scroll: f32) {
    let mut offset = scrollable.offset();
    match axis {
        Axis::Vertical => offset.y = px(-positive_scroll),
        Axis::Horizontal => offset.x = px(-positive_scroll),
    }
    scrollable.set_offset(offset);
}

impl Element for Scrollbar {
    type RequestLayoutState = ();
    type PrepaintState = ScrollbarPrepaint;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let zero = Length::from(px(0.0));
        let style = Style {
            position: Position::Absolute,
            inset: Edges {
                top: zero,
                right: zero,
                bottom: zero,
                left: zero,
            },
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        let shared = if let Some(global_id) = id {
            window.with_element_state(global_id, |state: Option<ScrollbarSharedState>, _| {
                let st = state.unwrap_or_default();
                (st.0.clone(), st)
            })
        } else {
            Rc::new(RefCell::new(ScrollbarInteraction::default()))
        };

        let max_offset = self.scrollable.max_offset();
        let offset = self.scrollable.offset();
        let viewport_size = self.scrollable.viewport_size(bounds.size);
        let thickness = f32::from(self.track_thickness);
        let min_thumb = f32::from(self.min_thumb_len);

        let wants_v = self.axes.shows_vertical() && f32::from(max_offset.y) > 0.5;
        let wants_h = self.axes.shows_horizontal() && f32::from(max_offset.x) > 0.5;
        let corner_gap = if wants_v && wants_h { thickness } else { 0.0 };

        let layout_input = AxisLayoutInput {
            bounds,
            track_thickness: thickness,
            corner_gap,
            viewport_size,
            max_offset,
            offset,
            min_thumb_len: min_thumb,
        };
        let mut build = |axis| build_axis_layout(axis, &layout_input, window);

        ScrollbarPrepaint {
            shared,
            vertical: wants_v.then(|| build(Axis::Vertical)).flatten(),
            horizontal: wants_h.then(|| build(Axis::Horizontal)).flatten(),
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let theme = cx.theme();
        let radius = theme.radii.sm;
        let interaction = prepaint.shared.borrow().clone();

        for bar in prepaint.vertical.iter().chain(prepaint.horizontal.iter()) {
            let is_dragging = interaction
                .dragging
                .is_some_and(|session| session.axis == bar.axis);
            let is_hovered =
                bar.hitbox.is_hovered(window) || interaction.hovered_axis == Some(bar.axis);
            let active = is_dragging || is_hovered;
            let thumb_bounds = if active {
                bar.thumb_bounds_active
            } else {
                bar.thumb_bounds_rest
            };
            window.paint_quad(quad(
                thumb_bounds,
                radius,
                theme.scrollbar_thumb(active),
                px(0.0),
                transparent_black(),
                BorderStyle::Solid,
            ));
        }

        let bars: Vec<AxisBarLayout> = prepaint
            .vertical
            .iter()
            .chain(prepaint.horizontal.iter())
            .cloned()
            .collect();
        if !bars.is_empty() {
            install_scrollbar_listeners(&bars, &prepaint.shared, &self.scrollable, window);
        }
    }
}

fn install_scrollbar_listeners(
    bars: &[AxisBarLayout],
    shared: &Rc<RefCell<ScrollbarInteraction>>,
    scrollable: &Scrollable,
    window: &mut Window,
) {
    let down_bars = bars.to_vec();
    let down_shared = shared.clone();
    let down_scroll = scrollable.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
            return;
        }
        for bar in &down_bars {
            if !bar.hitbox.is_hovered(window) {
                continue;
            }
            let pointer = axis_coord(event.position, bar.axis);
            let track_origin = axis_coord(bar.track_bounds.origin, bar.axis);
            let thumb_start = track_origin + bar.geometry.thumb_start;
            let thumb_end = thumb_start + bar.geometry.thumb_len;

            let grab_offset = if pointer >= thumb_start && pointer <= thumb_end {
                pointer - thumb_start
            } else {
                let center_grab = bar.geometry.thumb_len * 0.5;
                let scroll_pos = compute_scroll_offset_from_pointer(
                    pointer,
                    track_origin,
                    bar.geometry.track_len,
                    bar.geometry.thumb_len,
                    center_grab,
                    bar.max_scroll,
                );
                apply_axis_scroll(&down_scroll, bar.axis, scroll_pos);
                center_grab
            };

            down_scroll.drag_started();
            down_shared.borrow_mut().dragging = Some(DragSession {
                axis: bar.axis,
                grab_offset,
                track_origin,
                track_len: bar.geometry.track_len,
                thumb_len: bar.geometry.thumb_len,
                max_scroll: bar.max_scroll,
            });
            cx.stop_propagation();
            window.refresh();
            break;
        }
    });

    let move_bars = bars.to_vec();
    let move_shared = shared.clone();
    let move_scroll = scrollable.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _cx| {
        if phase != DispatchPhase::Capture {
            return;
        }
        if let Some(session) = move_shared.borrow().dragging {
            if event.pressed_button != Some(MouseButton::Left) {
                move_shared.borrow_mut().dragging = None;
                window.refresh();
                return;
            }
            let pointer = axis_coord(event.position, session.axis);
            let scroll_pos = compute_scroll_offset_from_pointer(
                pointer,
                session.track_origin,
                session.track_len,
                session.thumb_len,
                session.grab_offset,
                session.max_scroll,
            );
            apply_axis_scroll(&move_scroll, session.axis, scroll_pos);
            window.refresh();
            return;
        }

        let next_hovered = move_bars
            .iter()
            .find(|bar| bar.hitbox.is_hovered(window))
            .map(|bar| bar.axis);
        let mut state = move_shared.borrow_mut();
        if state.hovered_axis != next_hovered {
            state.hovered_axis = next_hovered;
            window.refresh();
        }
    });

    let up_shared = shared.clone();
    let up_scroll = scrollable.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, _cx| {
        if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
            return;
        }
        if up_shared.borrow_mut().dragging.take().is_some() {
            up_scroll.drag_ended();
            window.refresh();
        }
    });
}

/// Wheel listener for a nested sideways scroller (a code block's lines). GPUI runs the
/// element's own scroll listener before this one, so the inner offset still moves.
pub fn contain_scroll_x(
    handle: gpui::ScrollHandle,
) -> impl Fn(&gpui::ScrollEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    move |event, _, cx| {
        // A sideways wheel step (shift + wheel, a trackpad swipe) that this block
        // takes must not also reach a vertical scroller around it, which turns the
        // sideways delta into vertical movement.
        let sideways = event.delta.pixel_delta(gpui::px(1.0)).x != gpui::px(0.0);
        if sideways && handle.max_offset().x > gpui::px(0.0) {
            cx.stop_propagation();
        }
    }
}

/// Wheel listener for a single-row horizontal chip/tab strip: translates vertical mouse-wheel
/// deltas into horizontal scrolling (in addition to native sideways scrolling) when the strip
/// overflows, so users without a horizontal wheel/trackpad can still scroll every provider chip.
pub fn scroll_x_with_wheel(
    handle: gpui::ScrollHandle,
) -> impl Fn(&gpui::ScrollEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    move |event, _, cx| {
        let max_x = f32::from(handle.max_offset().x);
        if max_x <= 0.0 {
            return;
        }
        let delta = event.delta.pixel_delta(gpui::px(24.0));
        let dx = f32::from(delta.x);
        let dy = f32::from(delta.y);
        if dx != 0.0 {
            cx.stop_propagation();
        } else if dy != 0.0 {
            let cur = f32::from(handle.offset().x);
            let next = (cur + dy).clamp(-max_x, 0.0);
            handle.set_offset(gpui::point(gpui::px(next), handle.offset().y));
            cx.stop_propagation();
        }
    }
}

/// Wheel listener for a nested vertical scroller (a diff or code block inside
/// the transcript list): while its content overflows, the wheel scrolls only
/// it and does not also scroll the list around it. GPUI runs the element's own
/// scroll listener before this one, so the inner offset still moves.
pub fn contain_scroll(
    handle: gpui::ScrollHandle,
) -> impl Fn(&gpui::ScrollEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    move |_, _, cx| {
        if handle.max_offset().y > gpui::px(0.0) {
            cx.stop_propagation();
        }
    }
}
