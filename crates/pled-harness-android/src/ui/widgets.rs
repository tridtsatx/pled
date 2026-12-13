//! Buttons, cards and labels shared by the screens.

use gpui::{
    Div, ElementId, FontWeight, MouseButton, SharedString, Stateful, div, prelude::*, px, rgba,
};

use super::theme;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Primary,
    Secondary,
    Danger,
    /// Text only.
    Quiet,
}

/// A touch-sized button. The caller adds `on_click`; a disabled button gets none.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tone: Tone,
    enabled: bool,
) -> Stateful<Div> {
    let (fill, ink, edge) = match tone {
        Tone::Primary => (theme::accent(), theme::on_accent(), theme::accent()),
        Tone::Secondary => (theme::raised(), theme::strong(), theme::line()),
        Tone::Danger => (theme::raised(), theme::red(), theme::line()),
        Tone::Quiet => (rgba(0x00000000), theme::dim(), rgba(0x00000000)),
    };
    div()
        .id(id)
        .min_h(px(theme::TOUCH))
        .px(px(theme::GUTTER))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(10.))
        .border_1()
        .border_color(edge)
        .bg(fill)
        .text_color(ink)
        .text_size(px(15.))
        .font_weight(FontWeight::MEDIUM)
        .when(enabled, |button| button.active(|style| style.opacity(0.7)))
        .when(!enabled, |button| button.opacity(0.45))
        // A tap on a button must not reach the screen behind it, which closes the keyboard.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(label.into())
}

pub fn card() -> Div {
    div()
        .w_full()
        .p(px(12.))
        .rounded(px(12.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::surface())
}

/// A small caption above a field or a group.
pub fn label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(theme::SMALL_SIZE))
        .text_color(theme::dim())
        .child(text.into())
}

pub fn dot(color: gpui::Rgba) -> Div {
    div().size(px(8.)).flex_none().rounded_full().bg(color)
}
