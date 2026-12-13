//! The read-only file viewer in the Activity rail: one bounded page of a text file with syntax
//! colors (the transcript's `CodeBlock`), or a folder's entries; with the page walk of the
//! output viewer and the ways to open the file outside Pled (off in a remote window: the file
//! is on the host).

use std::path::Path;

use gpui::prelude::*;
use gpui::{AnyElement, App, SharedString, div, px};
use pled_harness_i18n::t;
use pled_harness_types::{PathKind, PathPage};

use crate::files::links::{FileKind, file_kind, file_name, file_url};
use crate::icons::{file_text_icon, folder_icon};
use crate::theme::ActiveTheme as _;
use crate::transcript::link_strip::render_shot;
use crate::transcript::shot_size::shot_size;
use crate::widgets::{Button, CodeBlock, Scrollbar};

use super::rail_detail::{RailDetailActions, RailDetailModel};
use super::rail_output::nav_buttons;

/// Narrowest screenshot frame drawn, whatever the column.
const MIN_SHOT_W: f32 = 120.0;

pub(super) fn render_file_detail(
    model: &RailDetailModel<'_>,
    actions: &RailDetailActions,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let Some(viewer) = model.file else {
        return div().flex_1().into_any_element();
    };
    let page = viewer.page();
    let path = viewer.path().to_owned();
    let paged = page.is_some_and(|page| page.kind == PathKind::File && !page.binary);
    // The screenshot fills the column (its border and the header's padding left out), so
    // widening the column widens the preview.
    let shot_w = (f32::from(model.width)
        - f32::from(theme.borders.thin)
        - 2.0 * f32::from(theme.spacing.s12))
    .max(MIN_SHOT_W);

    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .p(theme.spacing.s12)
                .border_b(theme.borders.thin)
                .border_color(theme.line)
                .flex()
                .flex_col()
                .gap(theme.spacing.s8)
                .child(
                    div()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_dim)
                        .child(SharedString::from(path.clone())),
                )
                .child(
                    div()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child(viewer.status()),
                )
                .when_some(viewer.pager().error().map(str::to_owned), |this, error| {
                    this.child(
                        div()
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.red)
                            .child(error),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(theme.spacing.s6)
                        .when(paged, |this| {
                            this.children(nav_buttons(
                                "rail-file-nav",
                                viewer.pager(),
                                &actions.on_file_nav,
                            ))
                        })
                        .children(outside_buttons(page, model, actions)),
                )
                .when_some(model.remote_host, |this, host| {
                    this.child(
                        div()
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(t!("shell-rail-file-remote-open-off", host = host)),
                    )
                })
                .when_some(model.file_preview.clone(), |this, state| {
                    this.child(render_shot(
                        0,
                        file_url(&path),
                        state,
                        shot_size(shot_w),
                        theme,
                    ))
                }),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(
                    div()
                        .id("rail-file-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&model.scroll_handle)
                        .p(theme.spacing.s8)
                        .flex()
                        .flex_col()
                        .gap(theme.spacing.s2)
                        .children(page.map(|page| render_body(page, actions, cx))),
                )
                .child(Scrollbar::vertical(
                    "rail-file-vbar",
                    model.scroll_handle.clone(),
                )),
        )
        .into_any_element()
}

/// Open in editor / Open folder / Open in browser + Preview, for a file on this computer.
fn outside_buttons(
    page: Option<&PathPage>,
    model: &RailDetailModel<'_>,
    actions: &RailDetailActions,
) -> Vec<Button> {
    let Some(page) = page.filter(|_| model.remote_host.is_none()) else {
        return Vec::new();
    };
    let path = page.path.clone();
    match page.kind {
        PathKind::Dir => vec![
            Button::new("rail-file-open-folder", t!("shell-rail-file-open-folder"))
                .small()
                .on_click(move |_, _, cx| cx.open_with_system(Path::new(&path))),
        ],
        PathKind::File => match file_kind(&page.path) {
            FileKind::Html => {
                let url = file_url(&page.path);
                let browse = url.clone();
                let on_preview = actions.on_preview.clone();
                vec![
                    Button::new("rail-file-browser", t!("shell-rail-file-open-browser"))
                        .small()
                        .on_click(move |_, _, cx| cx.open_url(&browse)),
                    Button::new("rail-file-preview", t!("shell-rail-file-preview"))
                        .small()
                        .ghost()
                        .on_click(move |_, window, cx| on_preview(url.clone(), window, cx)),
                ]
            }
            FileKind::Text | FileKind::Image => vec![
                Button::new("rail-file-editor", t!("shell-rail-file-open-editor"))
                    .small()
                    .on_click(move |_, _, cx| cx.open_with_system(Path::new(&path))),
            ],
        },
    }
}

fn render_body(page: &PathPage, actions: &RailDetailActions, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let note = |text: String| {
        div()
            .p(theme.spacing.s6)
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg_faint)
            .child(text)
            .into_any_element()
    };
    match page.kind {
        PathKind::Dir if page.entries.is_empty() => note(t!("shell-rail-file-empty-folder")),
        PathKind::Dir => div()
            .flex()
            .flex_col()
            .children(page.entries.iter().enumerate().map(|(ix, entry)| {
                let link = file_url(&format!(
                    "{}/{}",
                    page.path.trim_end_matches(['/', '\\']),
                    entry.name
                ));
                let on_open = actions.on_open_link.clone();
                let icon: AnyElement = if entry.dir {
                    folder_icon(theme.fg_dim, px(13.0)).into_any_element()
                } else {
                    file_text_icon(theme.fg_dim, px(13.0)).into_any_element()
                };
                div()
                    .id(("rail-file-entry", ix))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s6)
                    .px(theme.spacing.s6)
                    .py(theme.spacing.s2)
                    .rounded(theme.radii.xs)
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.surface_2))
                    .on_click(move |_, window, cx| on_open(link.clone(), window, cx))
                    .child(icon)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.fg)
                            .child(entry.name.clone()),
                    )
                    .when(!entry.dir, |this| {
                        this.child(
                            div()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_faint)
                                .child(crate::app::output_viewer::format_bytes(entry.bytes)),
                        )
                    })
                    .into_any_element()
            }))
            .into_any_element(),
        PathKind::File if page.binary => {
            note(t!("shell-rail-file-not-text", name = file_name(&page.path)))
        }
        PathKind::File if page.text.is_empty() => note(t!("shell-rail-file-empty-file")),
        PathKind::File => CodeBlock::new(("rail-file-code", page.offset), page.text.clone())
            .lang_hint(file_name(&page.path).to_owned())
            .show_header(false)
            .show_line_numbers(page.offset == 0)
            .into_any_element(),
    }
}
