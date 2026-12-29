//! Rendering for queued steering chips above the composer and removable image/file
//! attachment chips with 40×40 thumbnails inside the composer card.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{AnyElement, Context, MouseButton, ObjectFit, div, img, px};
use pled_harness_i18n::t;

use crate::files::attach_chip::{KindMark, kind_of_path, mark_of, render_mark};
use crate::icons::x_icon;
use crate::theme::Theme;
use crate::widgets::tooltip::text_tooltip;
use crate::widgets::{Button, Chip, ChipTone, IconButton, Tooltip};

use super::Composer;
use super::chips::{AttachmentChip, AttachmentKind};

const THUMB_EDGE: f32 = 40.0;
const MAX_STEER_PREVIEW_CHARS: usize = 64;

/// Renders the queued "steer" chips strip shown above the composer while a turn is running.
pub(super) fn render_queued_steers(
    steers: &[String],
    theme: &Theme,
    cx: &mut Context<Composer>,
) -> Option<AnyElement> {
    if steers.is_empty() {
        return None;
    }

    let chips = steers.iter().map(|steer| {
        let preview = truncate_steer_label(steer);
        Chip::new(t!("composer-steer-queued", preview = preview)).tone(ChipTone::Strong)
    });

    let send_now_btn = div()
        .id(("composer-queued-send-now-wrap", cx.entity_id()))
        .tooltip(Tooltip::build(
            t!("composer-action-send-now"),
            vec![gpui::SharedString::from(t!(
                "composer-action-send-now-tooltip"
            ))],
            Some(gpui::SharedString::new_static("Ctrl+Enter")),
        ))
        .child(
            Button::new(
                ("composer-queued-send-now", cx.entity_id()),
                t!("composer-action-send-now"),
            )
            .small()
            .on_click(cx.listener(|composer, _, _window, cx| {
                composer.send_queued_now(cx);
            })),
        );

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
            .child(send_now_btn)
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
        let can_open_lightbox = is_image && preview.is_some();
        let is_pasted = chip.as_pasted_text().is_some();

        let thumb: AnyElement = if let Some(image_handle) = preview {
            img(image_handle)
                .size(px(THUMB_EDGE))
                .object_fit(ObjectFit::Cover)
                .rounded(theme.radii.xs)
                .flex_shrink_0()
                .into_any_element()
        } else {
            // A type the name does not settle is drawn as a plain document.
            let mark = match &chip.kind {
                AttachmentKind::File { path, is_dir, .. } => {
                    kind_of_path(path, *is_dir).map_or(KindMark::Text, mark_of)
                }
                AttachmentKind::Uploaded { name, .. } => {
                    kind_of_path(Path::new(name), false).map_or(KindMark::Text, mark_of)
                }
                AttachmentKind::PastedText { .. } => KindMark::Text,
                AttachmentKind::Image(_) => KindMark::Image,
            };
            render_mark(mark, theme)
        };

        let (drag_path, drag_is_dir) = match &chip.kind {
            AttachmentKind::File { path, is_dir, .. } => {
                (path.is_absolute().then(|| path.clone()), *is_dir)
            }
            AttachmentKind::Image(img) => (
                img.path.as_ref().filter(|p| p.is_absolute()).cloned(),
                false,
            ),
            AttachmentKind::Uploaded { .. } | AttachmentKind::PastedText { .. } => (None, false),
        };
        let body = crate::files::drag::attach_external_file_drag(
            div()
                .id(("composer-attach-open", chip_id))
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s8)
                .flex_1()
                .min_w_0()
                .when(can_open_lightbox, |this| {
                    this.cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(move |composer, _, window, cx| {
                            composer.open_lightbox(chip_id, window, cx);
                        }))
                })
                .when(is_pasted, |this| {
                    this.cursor_pointer()
                        .tooltip(text_tooltip(gpui::SharedString::from(t!(
                            "composer-attach-pasted-tooltip"
                        ))))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(move |composer, _, window, cx| {
                            composer.open_paste_editor(chip_id, window, cx);
                        }))
                }),
            drag_path,
            drag_is_dir,
            true,
        )
        .child(thumb)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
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
            .min_w_0()
            .overflow_hidden()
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
