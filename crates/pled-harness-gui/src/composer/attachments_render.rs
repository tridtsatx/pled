//! Rendering for queued steering chips above the composer and removable image/file
//! attachment chips with 40×40 thumbnails inside the composer card.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{AnyElement, Context, MouseButton, ObjectFit, div, img, px};
use pled_harness_i18n::t;

use crate::icons::{file_text_icon, folder_icon, x_icon};
use crate::theme::Theme;
use crate::widgets::{Chip, ChipTone, IconButton};

use super::Composer;
use super::chips::{AttachmentChip, AttachmentKind};

const THUMB_EDGE: f32 = 40.0;
const MAX_STEER_PREVIEW_CHARS: usize = 64;

/// Renders the queued "steer" chips strip shown above the composer while a turn is running.
pub(super) fn render_queued_steers(steers: &[String], theme: &Theme) -> Option<AnyElement> {
    if steers.is_empty() {
        return None;
    }

    let chips = steers.iter().map(|steer| {
        let preview = truncate_steer_label(steer);
        Chip::new(t!("composer-steer-queued", preview = preview)).tone(ChipTone::Cyan)
    });

    Some(
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(theme.spacing.s6)
            .mb(theme.spacing.s6)
            .children(chips)
            .child(
                div()
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_faint)
                    .child(t!("composer-steer-delivered-hint")),
            )
            .into_any_element(),
    )
}

/// Renders the removable attachment chips row (thumbnails + name + meta + remove `×`).
pub(super) fn render_attachment_row(
    chips: &[AttachmentChip],
    previews: &HashMap<u64, Arc<gpui::Image>>,
    theme: &Theme,
    cx: &mut Context<Composer>,
) -> Option<AnyElement> {
    if chips.is_empty() {
        return None;
    }

    let items = chips.iter().map(|chip| {
        let chip_id = chip.id;
        let preview = previews.get(&chip_id).cloned();
        let is_image = chip.as_image().is_some();

        let thumb: AnyElement = if let Some(image_handle) = preview {
            img(image_handle)
                .size(px(THUMB_EDGE))
                .object_fit(ObjectFit::Cover)
                .rounded(theme.radii.xs)
                .flex_shrink_0()
                .into_any_element()
        } else {
            let icon: AnyElement = match &chip.kind {
                AttachmentKind::File { is_dir: true, .. } => {
                    folder_icon(theme.fg_dim, px(18.0)).into_any_element()
                }
                AttachmentKind::File { is_dir: false, .. } | AttachmentKind::Image(_) => {
                    file_text_icon(theme.fg_dim, px(18.0)).into_any_element()
                }
            };
            div()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .size(px(THUMB_EDGE))
                .rounded(theme.radii.xs)
                .bg(theme.surface_2)
                .border(theme.borders.thin)
                .border_color(theme.line)
                .child(icon)
                .into_any_element()
        };

        let body = div()
            .id(("composer-attach-open", chip_id))
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s8)
            .min_w_0()
            .when(is_image, |this| {
                this.cursor_pointer().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |composer, _, window, cx| {
                        cx.stop_propagation();
                        composer.open_lightbox(chip_id, window, cx);
                    }),
                )
            })
            .child(thumb)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.fg_strong)
                            .child(chip.display_name.clone()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(chip.meta_label.clone()),
                    ),
            );

        let remove_btn = IconButton::new(
            ("composer-attach-remove", chip_id),
            x_icon(theme.fg_dim, px(13.0)),
        )
        .small()
        .on_click(cx.listener(move |composer, _, _window, cx| {
            composer.remove_attachment(chip_id, cx);
        }));

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s4)
            .p(theme.spacing.s4)
            .max_w(px(300.0))
            .rounded(theme.radii.sm)
            .border(theme.borders.thin)
            .border_color(theme.line_strong)
            .bg(theme.surface)
            .child(body)
            .child(remove_btn)
    });

    Some(
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(theme.spacing.s6)
            .px(theme.spacing.s8)
            .pt(theme.spacing.s8)
            .children(items)
            .into_any_element(),
    )
}

fn truncate_steer_label(text: &str) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(MAX_STEER_PREVIEW_CHARS).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}
