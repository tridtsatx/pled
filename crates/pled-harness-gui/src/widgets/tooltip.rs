//! Hover tooltip: a title, an optional dim description and an optional shortcut keycap.
//! Built only while the pointer rests on the element (GPUI creates the view per show).

use gpui::prelude::*;
use gpui::{AnyView, App, SharedString, Window, div, px};

use crate::theme::ActiveTheme as _;

use super::chip::Kbd;

/// The view GPUI shows under the pointer; see [`Tooltip::build`].
pub struct Tooltip {
    title: SharedString,
    details: Vec<SharedString>,
    shortcut: Option<SharedString>,
}

impl Tooltip {
    /// Tooltip builder for `.tooltip(...)`: `title` (bold), then `detail` (dim) and a `shortcut` keycap.
    pub fn build(
        title: impl Into<SharedString>,
        details: Vec<SharedString>,
        shortcut: Option<SharedString>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        let title = title.into();
        move |_window, cx| {
            let (title, details, shortcut) = (title.clone(), details.clone(), shortcut.clone());
            cx.new(|_| Self {
                title,
                details,
                shortcut,
            })
            .into()
        }
    }
}

impl Render for Tooltip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let style = &theme.components.popover;
        div()
            .max_w(px(320.0))
            .flex()
            .flex_col()
            .gap(theme.spacing.s2)
            .px(theme.spacing.s8)
            .py(theme.spacing.s6)
            .bg(style.bg)
            .border(style.border_width)
            .border_color(style.border_color)
            .rounded(theme.radii.sm)
            .shadow(vec![theme.shadow_pop.clone()])
            .font_family(theme.fonts.ui.clone())
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg_strong)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .child(self.title.clone())
                    .children(self.shortcut.clone().map(Kbd::new)),
            )
            .children(
                self.details
                    .iter()
                    .map(|line| div().text_color(theme.fg_dim).child(line.clone())),
            )
    }
}

/// A title-only tooltip, wrapped to 320 px.
pub fn text_tooltip(text: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    Tooltip::build(text, Vec::new(), None)
}
