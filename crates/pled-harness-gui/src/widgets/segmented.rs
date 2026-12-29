//! Segmented control primitive matching `.seg` in `base.css`.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, ElementId, FontWeight, IntoElement, KeyDownEvent, RenderOnce, SharedString, Window, div,
    px, transparent_black,
};

use crate::theme::ActiveTheme as _;

type ChangeHandler<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;

/// Single option item in a [`SegmentedControl`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmentedOption<T> {
    pub value: T,
    pub label: SharedString,
    pub badge: Option<SharedString>,
}

impl<T> SegmentedOption<T> {
    /// Creates an option pairing `value` with its visible `label`.
    pub fn new(value: T, label: impl Into<SharedString>) -> Self {
        Self {
            value,
            label: label.into(),
            badge: None,
        }
    }

    /// Attaches a trailing count or badge label inside the option button.
    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }
}

/// Exclusive segmented switcher matching `.seg` in `base.css`.
#[derive(IntoElement)]
pub struct SegmentedControl<T: Clone + PartialEq + 'static> {
    id: ElementId,
    options: Vec<SegmentedOption<T>>,
    selected: T,
    disabled: bool,
    full_width: bool,
    on_change: Option<ChangeHandler<T>>,
}

impl<T: Clone + PartialEq + 'static> SegmentedControl<T> {
    /// Creates a segmented control displaying `options` with `selected` highlighted.
    pub fn new(id: impl Into<ElementId>, options: Vec<SegmentedOption<T>>, selected: T) -> Self {
        Self {
            id: id.into(),
            options,
            selected,
            disabled: false,
            full_width: false,
            on_change: None,
        }
    }

    /// Stretches the control to fill its container width, dividing space evenly across options.
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Disables all options and dims the control.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Registers a callback invoked when the user picks a different option.
    pub fn on_change(mut self, handler: impl Fn(&T, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl<T: Clone + PartialEq + 'static> RenderOnce for SegmentedControl<T> {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let focus_shadow = theme.focus_ring_shadow();
        let parent_id = self.id.clone();
        let selected_index = self
            .options
            .iter()
            .position(|opt| opt.value == self.selected);
        let values: Vec<T> = self.options.iter().map(|opt| opt.value.clone()).collect();
        let key_handler = self.on_change.clone();

        let buttons = self.options.into_iter().enumerate().map(|(ix, option)| {
            let is_selected = option.value == self.selected;
            let value = option.value;
            let on_change = self.on_change.clone();

            let (bg, border, fg, weight) = if is_selected {
                (
                    theme.raised,
                    theme.line,
                    theme.fg_strong,
                    FontWeight::SEMIBOLD,
                )
            } else {
                (
                    transparent_black(),
                    transparent_black(),
                    theme.fg_dim,
                    FontWeight::NORMAL,
                )
            };

            div()
                .id((parent_id.clone(), format!("opt-{ix}")))
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(theme.spacing.s4)
                .h(theme.components.tab.height)
                .px(theme.components.tab.pad_x)
                .when(self.full_width, |this| this.flex_1().min_w_0())
                .rounded(theme.components.tab.radius)
                .border(theme.components.tab.border_width)
                .border_color(border)
                .bg(bg)
                .text_color(fg)
                .text_size(theme.components.tab.font_size)
                .font_weight(weight)
                .whitespace_nowrap()
                .when(!self.disabled, |this| {
                    this.focusable()
                        .cursor_pointer()
                        .when(!is_selected, |el| el.hover(|s| s.text_color(theme.fg)))
                        .focus_visible(|s| s.shadow(vec![focus_shadow.clone()]))
                        .on_click(move |_event, window, cx| {
                            if !is_selected && let Some(handler) = &on_change {
                                handler(&value, window, cx);
                            }
                        })
                })
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .truncate()
                        .child(option.label),
                )
                .when_some(option.badge, |this, badge| {
                    this.child(
                        div()
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(if is_selected {
                                theme.fg_dim
                            } else {
                                theme.fg_faint
                            })
                            .child(badge),
                    )
                })
        });

        div()
            .id(self.id)
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .when(self.full_width, |this| this.w_full())
            .p(theme.spacing.s2)
            .gap(px(1.0))
            .bg(theme.surface)
            .border(theme.borders.thin)
            .border_color(theme.line)
            .rounded(theme.radii.md)
            .when(self.disabled, |this| this.opacity(0.45))
            .when(!self.disabled, |this| {
                this.on_key_down(move |event: &KeyDownEvent, window, cx| {
                    let Some(handler) = &key_handler else {
                        return;
                    };
                    if values.is_empty() {
                        return;
                    }
                    let current = selected_index.unwrap_or(0);
                    let next = match event.keystroke.key.as_str() {
                        "left" => current.checked_sub(1).unwrap_or(values.len() - 1),
                        "right" => (current + 1) % values.len(),
                        "home" => 0,
                        "end" => values.len() - 1,
                        _ => return,
                    };
                    if next != current || selected_index.is_none() {
                        cx.stop_propagation();
                        handler(&values[next], window, cx);
                    }
                })
            })
            .children(buttons)
    }
}
