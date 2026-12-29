//! Square toggle switch primitive matching `.switch` in `base.css`.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{App, ElementId, Hsla, IntoElement, RenderOnce, SharedString, Window, div};

use crate::theme::{ActiveTheme as _, Theme};

#[cfg(test)]
#[path = "switch_tests.rs"]
mod switch_tests;

type ToggleHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Track and knob colors for one switch state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwitchColors {
    pub track: Hsla,
    pub border: Hsla,
    pub knob: Hsla,
}

/// Colors for `checked`: on is a solid accent track with an `on_accent` knob (light track
/// and dark knob in the dark theme, the inverse in the light theme); off is a neutral
/// gray track with a `fg_dim` knob.
pub fn switch_colors(theme: &Theme, checked: bool) -> SwitchColors {
    if checked {
        SwitchColors {
            track: theme.accent,
            border: theme.accent,
            knob: theme.on_accent,
        }
    } else {
        SwitchColors {
            track: theme.line_strong,
            border: theme.line_strong,
            knob: theme.fg_dim,
        }
    }
}

/// Square binary switch matching the mockup's `.switch` styling.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    checked: bool,
    disabled: bool,
    label: Option<SharedString>,
    on_change: Option<ToggleHandler>,
}

impl Switch {
    /// Creates a toggle switch reflecting `checked`.
    pub fn new(id: impl Into<ElementId>, checked: bool) -> Self {
        Self {
            id: id.into(),
            checked,
            disabled: false,
            label: None,
            on_change: None,
        }
    }

    /// Attaches an accessible inline label next to the switch track.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Disables user interaction and dims the control.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Registers a callback receiving the next checked boolean value.
    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let focus_shadow = theme.focus_ring_shadow();
        let next_checked = !self.checked;

        let colors = switch_colors(theme, self.checked);
        let style = &theme.components.switch;

        let track = div()
            .flex()
            .flex_row()
            .items_center()
            .when(self.checked, |this| this.justify_end())
            .when(!self.checked, |this| this.justify_start())
            .w(style.width)
            .h(style.height)
            .p(theme.spacing.s2)
            .rounded(style.radius)
            .border(style.border_width)
            .border_color(colors.border)
            .bg(colors.track)
            .child(
                div()
                    .size(style.knob_size)
                    .rounded(style.knob_radius)
                    .bg(colors.knob),
            );

        let has_label = self.label.is_some();
        div()
            .id(self.id)
            .flex()
            .flex_row()
            .items_center()
            .when(!has_label, |this| this.flex_shrink_0())
            .when(has_label, |this| this.max_w_full().min_w_0())
            .gap(theme.spacing.s8)
            .when(self.disabled, |this| this.opacity(0.45).cursor_default())
            .when(!self.disabled, |this| {
                this.focusable()
                    .cursor_pointer()
                    .focus_visible(|s| s.shadow(vec![focus_shadow]))
                    .when_some(self.on_change, |el, handler| {
                        el.on_click(move |_event, window, cx| {
                            handler(next_checked, window, cx);
                        })
                    })
            })
            .child(track)
            .when_some(self.label, |this, label| {
                this.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg)
                        .child(label),
                )
            })
    }
}
