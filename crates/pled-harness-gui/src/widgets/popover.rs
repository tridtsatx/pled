//! Anchored deferred popover overlay with flip placement, outside-click/Esc dismiss, and focus restore.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    Anchor, AnyElement, App, Bounds, ElementId, Entity, FocusHandle, IntoElement, KeyDownEvent,
    Pixels, Point, RenderOnce, Size, Window, anchored, deferred, div, point, px,
};

use crate::theme::ActiveTheme as _;

type CloseHandler = Rc<dyn Fn(&mut Window, &mut App)>;
type ContentBuilder = Box<dyn FnOnce(&mut Window, &mut App) -> AnyElement>;

/// Preferred vertical side relative to the anchor bounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PopoverSide {
    #[default]
    Bottom,
    Top,
}

/// Preferred horizontal edge alignment relative to the anchor bounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PopoverAlign {
    /// Aligns popover left edge with anchor left edge (flips to `End` on right overflow).
    #[default]
    Start,
    /// Aligns popover right edge with anchor right edge (flips to `Start` on left overflow).
    End,
}

/// Placement preferences and viewport constraints for a [`Popover`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopoverPlacementConfig {
    pub preferred_side: PopoverSide,
    pub preferred_align: PopoverAlign,
    pub offset: Pixels,
    pub viewport_margin: Pixels,
}

impl Default for PopoverPlacementConfig {
    fn default() -> Self {
        Self {
            preferred_side: PopoverSide::Bottom,
            preferred_align: PopoverAlign::Start,
            offset: px(4.0),
            viewport_margin: px(8.0),
        }
    }
}

/// Computed placement origin and resolved side/alignment after viewport flipping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopoverPlacement {
    pub origin: Point<Pixels>,
    pub side: PopoverSide,
    pub align: PopoverAlign,
}

fn axis_overflow(start: f32, extent: f32, limit: f32, margin: f32) -> f32 {
    let min_edge = margin;
    let max_edge = (limit - margin).max(min_edge);
    (min_edge - start).max(0.0) + ((start + extent) - max_edge).max(0.0)
}

fn clamp_to_viewport(start: f32, extent: f32, limit: f32, margin: f32) -> f32 {
    let min_origin = margin;
    let max_origin = (limit - margin - extent).max(min_origin);
    start.clamp(min_origin, max_origin)
}

/// Computes window coordinates for a popover attached to `anchor`, flipping vertically and
/// horizontally if the preferred placement overflows the viewport and clamping inside `viewport_margin`.
pub fn compute_popover_placement(
    anchor: Bounds<Pixels>,
    popover_size: Size<Pixels>,
    viewport: Size<Pixels>,
    config: PopoverPlacementConfig,
) -> PopoverPlacement {
    let offset = f32::from(config.offset);
    let margin = f32::from(config.viewport_margin);
    let pop_w = f32::from(popover_size.width);
    let pop_h = f32::from(popover_size.height);
    let view_w = f32::from(viewport.width);
    let view_h = f32::from(viewport.height);

    let y_bottom = f32::from(anchor.bottom()) + offset;
    let y_top = f32::from(anchor.top()) - offset - pop_h;

    let (pref_y, alt_y, alt_side) = match config.preferred_side {
        PopoverSide::Bottom => (y_bottom, y_top, PopoverSide::Top),
        PopoverSide::Top => (y_top, y_bottom, PopoverSide::Bottom),
    };

    let pref_v_overflow = axis_overflow(pref_y, pop_h, view_h, margin);
    let alt_v_overflow = axis_overflow(alt_y, pop_h, view_h, margin);
    let (chosen_y, side) = if pref_v_overflow > 0.0 && alt_v_overflow < pref_v_overflow {
        (alt_y, alt_side)
    } else {
        (pref_y, config.preferred_side)
    };

    let x_start = f32::from(anchor.left());
    let x_end = f32::from(anchor.right()) - pop_w;

    let (pref_x, alt_x, alt_align) = match config.preferred_align {
        PopoverAlign::Start => (x_start, x_end, PopoverAlign::End),
        PopoverAlign::End => (x_end, x_start, PopoverAlign::Start),
    };

    let pref_h_overflow = axis_overflow(pref_x, pop_w, view_w, margin);
    let alt_h_overflow = axis_overflow(alt_x, pop_w, view_w, margin);
    let (chosen_x, align) = if pref_h_overflow > 0.0 && alt_h_overflow < pref_h_overflow {
        (alt_x, alt_align)
    } else {
        (pref_x, config.preferred_align)
    };

    PopoverPlacement {
        origin: point(
            px(clamp_to_viewport(chosen_x, pop_w, view_w, margin).round()),
            px(clamp_to_viewport(chosen_y, pop_h, view_h, margin).round()),
        ),
        side,
        align,
    }
}

/// [`compute_popover_placement`] inside `frame` (where Pled Harness's UI sits in the window): the
/// popover flips and clamps against the frame's edges, in window coordinates.
pub fn place_in_frame(
    anchor: Bounds<Pixels>,
    popover_size: Size<Pixels>,
    frame: Bounds<Pixels>,
    config: PopoverPlacementConfig,
) -> PopoverPlacement {
    let local = Bounds::new(anchor.origin - frame.origin, anchor.size);
    let placed = compute_popover_placement(local, popover_size, frame.size, config);
    PopoverPlacement {
        origin: placed.origin + frame.origin,
        ..placed
    }
}

struct PopoverState {
    was_open: bool,
    focus_handle: FocusHandle,
    previous_focus: Option<FocusHandle>,
    measured_size: Option<Size<Pixels>>,
}

/// Deferred, anchored floating surface for menus, pickers, and contextual controls.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    open: bool,
    anchor: Bounds<Pixels>,
    placement: PopoverPlacementConfig,
    padding: Option<Pixels>,
    priority: usize,
    focus_on_open: bool,
    /// Whether clicking inside `anchor` should skip `on_mouse_down_out` (for toggle triggers).
    ignore_anchor_mouse_down_out: bool,
    content: ContentBuilder,
    on_close: Option<CloseHandler>,
}

impl Popover {
    /// Creates an anchored popover positioned relative to `anchor` in window coordinates.
    pub fn new<E: IntoElement + 'static>(
        id: impl Into<ElementId>,
        anchor: Bounds<Pixels>,
        content: impl FnOnce(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            open: true,
            anchor,
            placement: PopoverPlacementConfig::default(),
            padding: None,
            priority: 1,
            focus_on_open: true,
            ignore_anchor_mouse_down_out: false,
            content: Box::new(move |window, cx| content(window, cx).into_any_element()),
            on_close: None,
        }
    }

    /// Controls visibility; keeping `.open(false)` mounted allows clean focus restoration.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// Sets the preferred vertical side (`Bottom` or `Top`).
    pub fn preferred_side(mut self, side: PopoverSide) -> Self {
        self.placement.preferred_side = side;
        self
    }

    /// Sets the preferred horizontal alignment (`Start` or `End`).
    pub fn preferred_align(mut self, align: PopoverAlign) -> Self {
        self.placement.preferred_align = align;
        self
    }

    /// Sets the gap between anchor edge and popover surface (defaults to 4 px).
    pub fn offset(mut self, offset: Pixels) -> Self {
        self.placement.offset = offset;
        self
    }

    /// Sets the minimum clearance kept from window viewport edges (defaults to 8 px).
    pub fn viewport_margin(mut self, margin: Pixels) -> Self {
        self.placement.viewport_margin = margin;
        self
    }

    /// Overrides the container padding (defaults to 4 px).
    pub fn padding(mut self, padding: Pixels) -> Self {
        self.padding = Some(padding);
        self
    }

    /// Sets the deferred paint z-order priority (defaults to 1).
    pub fn priority(mut self, priority: usize) -> Self {
        self.priority = priority;
        self
    }

    /// Moves keyboard focus into the popover when it opens (defaults to `true`).
    pub fn focus_on_open(mut self, focus: bool) -> Self {
        self.focus_on_open = focus;
        self
    }

    /// Ignores outside mouse-down events falling inside `anchor`, so toggle buttons do not
    /// close and immediately re-open the popover on click.
    pub fn ignore_anchor_mouse_down_out(mut self, ignore: bool) -> Self {
        self.ignore_anchor_mouse_down_out = ignore;
        self
    }

    /// Called when the user presses `Esc` or clicks outside the popover.
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

fn close_and_restore(
    state: &Entity<PopoverState>,
    on_close: Option<&CloseHandler>,
    window: &mut Window,
    cx: &mut App,
) {
    let previous = state.update(cx, |s, _| {
        s.was_open = false;
        s.measured_size = None;
        s.previous_focus.take()
    });
    if let Some(handle) = previous {
        window.focus(&handle, cx);
    }
    if let Some(handler) = on_close {
        handler(window, cx);
    }
}

fn size_differs(previous: Option<Size<Pixels>>, next: Size<Pixels>) -> bool {
    match previous {
        None => true,
        Some(prev) => {
            (f32::from(prev.width) - f32::from(next.width)).abs() > 0.5
                || (f32::from(prev.height) - f32::from(next.height)).abs() > 0.5
        }
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state((self.id.clone(), "popover-state"), cx, |_, cx| {
            PopoverState {
                was_open: false,
                focus_handle: cx.focus_handle(),
                previous_focus: None,
                measured_size: None,
            }
        });

        if !self.open {
            let (was_open, focus_handle, previous) = state.update(cx, |s, _| {
                let was = s.was_open;
                s.was_open = false;
                s.measured_size = None;
                (was, s.focus_handle.clone(), s.previous_focus.take())
            });
            if was_open
                && focus_handle.contains_focused(window, cx)
                && let Some(prev) = previous
            {
                window.focus(&prev, cx);
            }
            return div().into_any_element();
        }

        let (focus_handle, measured_size, just_opened) = {
            let current = state.read(cx);
            (
                current.focus_handle.clone(),
                current.measured_size,
                !current.was_open,
            )
        };

        if just_opened {
            let prior_focus = if !self.focus_on_open || focus_handle.contains_focused(window, cx) {
                None
            } else {
                window.focused(cx)
            };
            state.update(cx, |s, _| {
                s.was_open = true;
                s.previous_focus = prior_focus;
                s.measured_size = None;
            });
            if self.focus_on_open {
                let handle = focus_handle.clone();
                window.on_next_frame(move |window, cx| {
                    if !handle.contains_focused(window, cx) {
                        window.focus(&handle, cx);
                    }
                });
            }
        }

        let theme = cx.theme();
        let style = theme.components.popover.clone();
        let pad = self.padding.unwrap_or(style.padding);
        let bg = style.bg;
        let border = style.border_color;
        let radius = style.radius;
        let shadow = theme.shadow_pop.clone();
        let ambient_shadow = gpui::BoxShadow {
            color: crate::theme::rgba_u8(
                0,
                0,
                0,
                if matches!(theme.mode, crate::theme::ThemeMode::Dark) {
                    0.22
                } else {
                    0.08
                },
            ),
            offset: point(px(0.0), px(2.0)),
            blur_radius: px(6.0),
            spread_radius: px(0.0),
            inset: false,
        };

        let body = (self.content)(window, cx);
        let frame = crate::frame::bounds(window, cx);

        let esc_state = state.clone();
        let esc_close = self.on_close.clone();
        let out_state = state.clone();
        let out_close = self.on_close;
        let out_anchor = self.anchor;
        let ignore_anchor = self.ignore_anchor_mouse_down_out;
        let measure_state = state;

        let surface = div()
            .id(self.id)
            .track_focus(&focus_handle)
            .occlude()
            .flex()
            .flex_col()
            .p(pad)
            .bg(bg)
            .border(style.border_width)
            .border_color(border)
            .rounded(radius)
            .shadow(vec![ambient_shadow, shadow])
            .on_mouse_down_out(move |event: &gpui::MouseDownEvent, window, cx| {
                if ignore_anchor && out_anchor.contains(&event.position) {
                    return;
                }
                close_and_restore(&out_state, out_close.as_ref(), window, cx);
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    close_and_restore(&esc_state, esc_close.as_ref(), window, cx);
                }
            })
            .child(body);

        let measured_wrapper = div()
            .on_children_prepainted(move |children_bounds, window, cx| {
                let Some(first) = children_bounds.first() else {
                    return;
                };
                let next_size = first.size;
                let changed = size_differs(measure_state.read(cx).measured_size, next_size);
                if changed {
                    measure_state.update(cx, |s, _| {
                        s.measured_size = Some(next_size);
                    });
                    window.on_next_frame(|window, _cx| {
                        window.refresh();
                    });
                }
            })
            .child(surface);

        let positioned = if let Some(size) = measured_size {
            let placed = place_in_frame(self.anchor, size, frame, self.placement);
            anchored()
                .position(placed.origin)
                .anchor(Anchor::TopLeft)
                .snap_to_window_with_margin(self.placement.viewport_margin)
                .child(measured_wrapper)
        } else {
            let (target_corner, pop_corner, off_y) = match (
                self.placement.preferred_side,
                self.placement.preferred_align,
            ) {
                (PopoverSide::Bottom, PopoverAlign::Start) => {
                    (Anchor::BottomLeft, Anchor::TopLeft, self.placement.offset)
                }
                (PopoverSide::Bottom, PopoverAlign::End) => {
                    (Anchor::BottomRight, Anchor::TopRight, self.placement.offset)
                }
                (PopoverSide::Top, PopoverAlign::Start) => {
                    (Anchor::TopLeft, Anchor::BottomLeft, -self.placement.offset)
                }
                (PopoverSide::Top, PopoverAlign::End) => (
                    Anchor::TopRight,
                    Anchor::BottomRight,
                    -self.placement.offset,
                ),
            };
            anchored()
                .attach(self.anchor, target_corner)
                .anchor(pop_corner)
                .offset(point(px(0.0), off_y))
                .snap_to_window_with_margin(self.placement.viewport_margin)
                .child(measured_wrapper)
        };

        deferred(positioned)
            .with_priority(self.priority)
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "popover_tests.rs"]
mod popover_tests;
