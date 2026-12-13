//! Pled's look in miniature: the "Graphite" dark palette and metrics of `pled-harness-gui`'s
//! theme (`theme/builtins.rs`, `Theme::dark`), and the few widgets this window needs, drawn like
//! the app's (square 2–3 px corners, thin borders, monospace for paths and numbers). The
//! installer does not link the app's GUI crate: it would carry the whole client into a
//! one-screen program.

use gpui::prelude::*;
use gpui::{
    App, ClickEvent, Div, ElementId, FontWeight, Hsla, Rgba, SharedString, Stateful, Window, div,
    px, relative, rgb, rgba,
};

pub const UI_FONT: &str = "IBM Plex Sans";
pub const MONO_FONT: &str = "JetBrains Mono";

pub fn bg() -> Rgba {
    rgb(0x161616)
}
pub fn surface() -> Rgba {
    rgb(0x1a1a1a)
}
pub fn hover() -> Rgba {
    rgb(0x212121)
}
pub fn line() -> Rgba {
    rgb(0x262626)
}
pub fn line_strong() -> Rgba {
    rgb(0x363636)
}
pub fn fg() -> Rgba {
    rgb(0xd4d4d4)
}
pub fn fg_strong() -> Rgba {
    rgb(0xf0f0f0)
}
pub fn fg_dim() -> Rgba {
    rgb(0x8f8f8f)
}
pub fn fg_faint() -> Rgba {
    rgb(0x6f6f6f)
}
pub fn accent() -> Rgba {
    rgb(0xd9d9d9)
}
pub fn accent_hover() -> Rgba {
    rgb(0xe8e8e8)
}
pub fn on_accent() -> Rgba {
    rgb(0x141414)
}
pub fn green() -> Rgba {
    rgb(0x98c379)
}
pub fn red() -> Rgba {
    rgb(0xe46c6c)
}
pub fn red_soft() -> Rgba {
    rgba(0xe46c6c1f)
}

/// Corner radii (`Radii::sm`, `Radii::md`).
pub const RADIUS_SM: f32 = 2.0;
pub const RADIUS_MD: f32 = 3.0;

type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Danger,
}

/// A 28 px button; a disabled one is dimmed and inert.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    kind: Kind,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (bg, hover_bg, border, text): (Hsla, Hsla, Hsla, Hsla) = match kind {
        Kind::Primary => (
            accent().into(),
            accent_hover().into(),
            accent().into(),
            on_accent().into(),
        ),
        Kind::Secondary => (
            gpui::transparent_black(),
            hover().into(),
            line_strong().into(),
            fg().into(),
        ),
        Kind::Danger => (
            gpui::transparent_black(),
            red_soft().into(),
            Hsla::from(red()).opacity(0.45),
            red().into(),
        ),
    };
    let on_click: Click = Box::new(on_click);
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(28.0))
        .px(px(14.0))
        .rounded(px(RADIUS_MD))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(text)
        .text_size(px(13.0))
        .when(kind == Kind::Primary, |this| {
            this.font_weight(FontWeight::SEMIBOLD)
        })
        .whitespace_nowrap()
        .child(label.into())
        .when(disabled, |this| this.opacity(0.45))
        .when(!disabled, move |this| {
            this.cursor_pointer()
                .hover(move |style| style.bg(hover_bg))
                .on_click(move |event, window, cx| on_click(event, window, cx))
        })
}

/// A square check box with its label; the whole row toggles.
pub fn checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let on_click: Click = Box::new(on_click);
    let mark = div()
        .size(px(14.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_SM))
        .border_1()
        .border_color(if checked { accent() } else { line_strong() })
        .when(checked, |this| {
            this.bg(accent())
                .child(div().size(px(6.0)).rounded(px(1.0)).bg(on_accent()))
        });
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .py(px(3.0))
        .text_size(px(13.0))
        .text_color(fg())
        .child(mark)
        .child(label.into())
        .when(disabled, |this| this.opacity(0.45))
        .when(!disabled, move |this| {
            this.cursor_pointer()
                .on_click(move |event, window, cx| on_click(event, window, cx))
        })
}

/// A thin determinate bar; `None` draws the empty track.
pub fn progress_bar(permille: Option<u32>) -> Div {
    div()
        .w_full()
        .h(px(3.0))
        .rounded(px(1.0))
        .bg(line())
        .overflow_hidden()
        .when_some(permille, |track, share| {
            let share = (share.min(1000) as f32 / 1000.0).max(0.02);
            track.child(div().h_full().w(relative(share)).bg(accent()))
        })
}

/// A small dim section label.
pub fn label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg_dim())
        .child(text.into())
}

/// A path or a number, in the monospace face.
pub fn mono(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(MONO_FONT)
        .text_size(px(12.5))
        .child(text.into())
}
