//! Full-window image lightbox modal shared by the composer (attachment chips) and the transcript
//! (images of sent messages). Esc, clicking the backdrop scrim, or clicking the close button
//! dismisses it; the owning view decides what dismissing means (`on_close`).

use gpui::prelude::*;
use gpui::{
    Anchor, AnyElement, Context, FocusHandle, FontWeight, ImageSource, KeyDownEvent, MouseButton,
    ObjectFit, SharedString, Window, anchored, deferred, div, img, px,
};
use pled_harness_i18n::t;

use crate::icons::x_icon;
use crate::theme::{Theme, rgba_u8};
use crate::widgets::IconButton;

/// Key context assigned to the image lightbox modal.
pub const LIGHTBOX_KEY_CONTEXT: &str = "ImageLightbox";

/// What the lightbox shows: a stable `id` (element ids), the caption and the picture itself
/// (`None` while it loads or when it cannot be shown).
pub struct LightboxContent {
    pub id: u64,
    pub name: SharedString,
    pub meta: SharedString,
    pub image: Option<ImageSource>,
}

/// Renders the full-window lightbox overlay for `content`; `on_close` runs on Esc, a click on the
/// backdrop and on the close button.
pub fn render_lightbox<V: 'static>(
    content: LightboxContent,
    on_close: fn(&mut V, &mut Window, &mut Context<V>),
    focus_handle: &FocusHandle,
    theme: &Theme,
    window: &Window,
    cx: &mut Context<V>,
) -> AnyElement {
    let LightboxContent {
        id,
        name,
        meta,
        image: preview,
    } = content;
    let frame = crate::frame::bounds(window, cx);
    let viewport = frame.size;
    let max_img_w = (f32::from(viewport.width) - 96.0).max(160.0);
    let max_img_h = (f32::from(viewport.height) - 140.0).max(120.0);

    let image_view: AnyElement = if let Some(source) = preview {
        img(source)
            .max_w(px(max_img_w))
            .max_h(px(max_img_h))
            .object_fit(ObjectFit::Contain)
            .rounded(theme.radii.sm)
            .border(theme.borders.thin)
            .border_color(theme.line_strong)
            .bg(theme.bg)
            .into_any_element()
    } else {
        div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(320.0))
            .h(px(200.0))
            .rounded(theme.radii.sm)
            .border(theme.borders.thin)
            .border_color(theme.line_strong)
            .bg(theme.surface)
            .text_size(theme.font_sizes.fs_13)
            .text_color(theme.fg_dim)
            .child(t!("transcript-lightbox-unavailable"))
            .into_any_element()
    };

    let caption = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s12)
        .pt(theme.spacing.s8)
        .text_size(theme.font_sizes.fs_12)
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgba_u8(238, 240, 243, 1.0))
                .child(name),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_color(rgba_u8(178, 184, 194, 1.0))
                .child(meta),
        )
        .child(div().flex_1())
        .child(
            div()
                .flex_shrink_0()
                .text_color(rgba_u8(135, 140, 150, 1.0))
                .child(t!("transcript-lightbox-esc-closes")),
        )
        .child(
            div().flex_shrink_0().child(
                IconButton::new(
                    ("lightbox-close", id),
                    x_icon(rgba_u8(205, 209, 216, 1.0), px(15.0)),
                )
                .small()
                .on_click(cx.listener(move |view, _, window, cx| on_close(view, window, cx))),
            ),
        );

    let figure = div()
        .id(("lightbox-figure", id))
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .flex()
        .flex_col()
        .items_center()
        .w_full()
        .max_w(px(max_img_w))
        .child(image_view)
        .child(caption);

    let scrim = div()
        .id(("lightbox-scrim", cx.entity_id()))
        .key_context(LIGHTBOX_KEY_CONTEXT)
        .track_focus(focus_handle)
        .occlude()
        .w(viewport.width)
        .h(viewport.height)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .p(theme.spacing.s32)
        .bg(rgba_u8(6, 7, 9, 0.82))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |view, _, window, cx| {
                cx.stop_propagation();
                on_close(view, window, cx);
            }),
        )
        .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                cx.stop_propagation();
                on_close(view, window, cx);
            }
        }))
        .child(figure);

    let overlay = anchored()
        .position(frame.origin)
        .anchor(Anchor::TopLeft)
        .child(scrim);

    deferred(overlay).with_priority(10).into_any_element()
}
