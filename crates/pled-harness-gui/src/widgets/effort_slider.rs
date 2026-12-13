//! Discrete effort level slider with square thumb, drag snapping, and keyboard navigation.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, Bounds, DragMoveEvent, ElementId, Empty, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, Pixels, RenderOnce, SharedString, Window, canvas, div, px, relative,
};
use pled_harness_i18n::t;

use crate::theme::ActiveTheme as _;

type ChangeHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Single discrete step definition for [`EffortSlider`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffortLevel {
    pub id: SharedString,
    pub label: SharedString,
    pub description: Option<SharedString>,
}

impl EffortLevel {
    /// Creates an effort level entry with stable key `id` and display `label`.
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            description: None,
        }
    }

    /// Attaches an explanatory hint shown beside the active value when provided.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Standard 7-level effort preset from the mockup catalog.
    pub fn default_levels() -> Vec<Self> {
        vec![
            Self::new("off", t!("transcript-effort-off")),
            Self::new("minimal", t!("transcript-effort-minimal")),
            Self::new("low", t!("transcript-effort-low")),
            Self::new("medium", t!("transcript-effort-medium")),
            Self::new("high", t!("transcript-effort-high")),
            Self::new("xhigh", t!("transcript-effort-xhigh")),
            Self::new("max", t!("transcript-effort-max")),
        ]
    }
}

/// Returns the normalized `0.0..=1.0` track position for step `index` out of `count`.
pub fn level_fraction(index: usize, count: usize) -> f32 {
    if count <= 1 {
        return 0.0;
    }
    let clamped = index.min(count - 1);
    clamped as f32 / (count - 1) as f32
}

/// Converts a window `pointer_x` inside `track_left..track_left + track_width` into `0.0..=1.0`.
pub fn fraction_from_x(pointer_x: f32, track_left: f32, track_width: f32) -> f32 {
    if track_width <= 0.0 {
        return 0.0;
    }
    ((pointer_x - track_left) / track_width).clamp(0.0, 1.0)
}

/// Snaps `pointer_x` on `track_left..track_left + track_width` to the nearest discrete index.
pub fn snap_slider_index(pointer_x: f32, track_left: f32, track_width: f32, count: usize) -> usize {
    if count <= 1 || track_width <= 0.0 {
        return 0;
    }
    let frac = fraction_from_x(pointer_x, track_left, track_width);
    let max_idx = count - 1;
    let snapped = (frac * max_idx as f32).round();
    (snapped as usize).min(max_idx)
}

#[derive(Clone)]
struct SliderDrag {
    slider_id: ElementId,
}

struct SliderTrackBounds(Bounds<Pixels>);

/// Discrete notched slider with a square 14×18 px thumb matching `EffortSlider.jsx`.
#[derive(IntoElement)]
pub struct EffortSlider {
    id: ElementId,
    levels: Vec<EffortLevel>,
    selected: usize,
    disabled: bool,
    show_labels: bool,
    on_change: Option<ChangeHandler>,
}

impl EffortSlider {
    /// Creates a slider over `levels` with `selected` highlighted.
    pub fn new(id: impl Into<ElementId>, levels: Vec<EffortLevel>, selected: usize) -> Self {
        Self {
            id: id.into(),
            levels,
            selected,
            disabled: false,
            show_labels: true,
            on_change: None,
        }
    }

    /// Disables dragging, clicking ticks, and keyboard navigation.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Shows or hides the clickable level labels underneath the track.
    pub fn show_labels(mut self, show: bool) -> Self {
        self.show_labels = show;
        self
    }

    /// Invoked whenever user input selects a different level index.
    pub fn on_change(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for EffortSlider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let count = self.levels.len();
        let current = if count == 0 {
            0
        } else {
            self.selected.min(count - 1)
        };
        let frac = level_fraction(current, count);

        let track_state = window.use_keyed_state((self.id.clone(), "track-bounds"), cx, |_, _| {
            SliderTrackBounds(Bounds::default())
        });

        let theme = cx.theme();
        let focus_shadow = theme.focus_ring_shadow();
        let parent_id = self.id.clone();

        let track_fill_w = relative(frac);

        let tick_elements = (0..count).map(|ix| {
            let tick_frac = level_fraction(ix, count);
            let reached = ix <= current;
            div()
                .absolute()
                .top(px(7.0))
                .left(relative(tick_frac))
                .w(px(0.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .child(div().flex_shrink_0().w(px(2.0)).h(px(8.0)).bg(if reached {
                    theme.accent
                } else {
                    theme.line_strong
                }))
        });

        let thumb = div()
            .absolute()
            .top(px(2.0))
            .left(relative(frac))
            .w(px(0.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(14.0))
                    .h(px(18.0))
                    .rounded(theme.radii.xs)
                    .bg(theme.fg_strong)
                    .border(theme.borders.thick)
                    .border_color(theme.accent),
            );

        let bounds_reader = track_state.clone();
        let track_probe = canvas(
            move |bounds, _window, cx| {
                bounds_reader.update(cx, |state, _| {
                    state.0 = bounds;
                });
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();

        let down_bounds = track_state;
        let down_handler = self.on_change.clone();
        let drag_handler = self.on_change.clone();
        let key_handler = self.on_change.clone();
        let label_handler = self.on_change;
        let drag_id = self.id.clone();
        let move_id = self.id.clone();

        let interactive_track = div()
            .id((parent_id.clone(), "track"))
            .relative()
            .w_full()
            .h(px(22.0))
            .when(!self.disabled && count > 1, |this| {
                this.cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        move |event: &MouseDownEvent, window, cx| {
                            let bounds = down_bounds.read(cx).0;
                            let next = snap_slider_index(
                                f32::from(event.position.x),
                                f32::from(bounds.origin.x),
                                f32::from(bounds.size.width),
                                count,
                            );
                            if next != current
                                && let Some(handler) = &down_handler
                            {
                                handler(next, window, cx);
                            }
                        },
                    )
                    .on_drag(SliderDrag { slider_id: drag_id }, |_, _, _, cx| {
                        cx.new(|_| Empty)
                    })
                    .on_drag_move::<SliderDrag>(
                        move |event: &DragMoveEvent<SliderDrag>, window, cx| {
                            if event.drag(cx).slider_id != move_id {
                                return;
                            }
                            let next = snap_slider_index(
                                f32::from(event.event.position.x),
                                f32::from(event.bounds.origin.x),
                                f32::from(event.bounds.size.width),
                                count,
                            );
                            if next != current
                                && let Some(handler) = &drag_handler
                            {
                                handler(next, window, cx);
                            }
                        },
                    )
            })
            .child(track_probe)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(9.0))
                    .h(px(4.0))
                    .rounded(theme.radii.xs)
                    .bg(theme.surface_2)
                    .border(theme.borders.thin)
                    .border_color(theme.line),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(9.0))
                    .w(track_fill_w)
                    .h(px(4.0))
                    .rounded(theme.radii.xs)
                    .bg(theme.accent),
            )
            .children(tick_elements)
            .child(thumb);

        let labels_row = self.show_labels.then(|| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .pt(theme.spacing.s4)
                .children(self.levels.into_iter().enumerate().map(|(ix, level)| {
                    let is_active = ix == current;
                    let handler = label_handler.clone();
                    div()
                        .id((parent_id.clone(), format!("lbl-{ix}")))
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(if is_active {
                            theme.accent_text
                        } else {
                            theme.fg_faint
                        })
                        .when(!self.disabled, |this| {
                            this.cursor_pointer()
                                .hover(|s| s.text_color(theme.fg))
                                .on_click(move |_event, window, cx| {
                                    if ix != current
                                        && let Some(cb) = &handler
                                    {
                                        cb(ix, window, cx);
                                    }
                                })
                        })
                        .child(level.label)
                }))
        });

        div()
            .id(self.id)
            .flex()
            .flex_col()
            .w_full()
            .px(px(7.0))
            .py(theme.spacing.s2)
            .rounded(theme.radii.sm)
            .when(self.disabled, |this| this.opacity(0.45))
            .when(!self.disabled, |this| {
                this.focusable()
                    .focus_visible(|s| s.shadow(vec![focus_shadow]))
                    .when(count > 1, |el| {
                        el.on_key_down(move |event: &KeyDownEvent, window, cx| {
                            let next = match event.keystroke.key.as_str() {
                                "left" | "down" => current.saturating_sub(1),
                                "right" | "up" => (current + 1).min(count - 1),
                                "home" => 0,
                                "end" => count - 1,
                                _ => return,
                            };
                            cx.stop_propagation();
                            if next != current
                                && let Some(handler) = &key_handler
                            {
                                handler(next, window, cx);
                            }
                        })
                    })
            })
            .child(interactive_track)
            .children(labels_row)
    }
}

#[cfg(test)]
#[path = "effort_slider_tests.rs"]
mod effort_slider_tests;
