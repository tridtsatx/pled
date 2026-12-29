//! The read-only file viewer in the Activity rail: rendered Markdown (with Source toggle) or
//! syntax-highlighted selectable source text, or a folder's entries; with copy/reload controls,
//! page walk when multi-page, and ways to open the file outside Pled (off in a remote window).

use std::path::Path;

use gpui::prelude::*;
use gpui::{AnyElement, App, FontWeight, SharedString, div, px};
use pled_harness_i18n::t;
use pled_harness_types::{PathKind, PathPage};

use crate::app::{FileViewMode, FileViewer};
use crate::files::cards::{kind_badge, kind_label};
use crate::files::links::{FileKind, file_kind, file_name, file_url, is_document_preview_path};
use crate::icons::{check_icon, copy_icon, file_text_icon, folder_icon, refresh_icon};
use crate::theme::ActiveTheme as _;
use crate::transcript::link_strip::render_shot;
use crate::transcript::shot_size::shot_size;
use crate::widgets::tooltip::text_tooltip;
use crate::widgets::{
    Button, Chip, ChipTone, CodeBlock, IconButton, SegmentedControl, SegmentedOption,
};

use super::rail::rail_scroll_view;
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
    let is_multi_page = viewer.pager().is_multi_page();
    let can_copy_content = page
        .is_some_and(|page| page.kind == PathKind::File && !page.binary && !page.text.is_empty());
    let can_render_md = viewer.can_render_markdown();
    let show_nav = paged && is_multi_page;
    let outside = outside_buttons(page, model, actions);
    let has_toolbar = can_render_md || can_copy_content || show_nav || !outside.is_empty();

    let kind = file_kind(&path);
    let is_doc_preview = page.is_some_and(|p| {
        p.kind == PathKind::File && !p.binary && is_document_preview_path(&p.path)
    });
    let status_text = match page {
        Some(page)
            if page.kind == PathKind::File
                && !page.binary
                && !page.text.is_empty()
                && !is_multi_page =>
        {
            let count = page.text.lines().count();
            format!(
                "{} · {}",
                t!("shell-rail-file-lines", count = count),
                viewer.status()
            )
        }
        Some(_) | None => viewer.status(),
    };

    // The screenshot fills the column (its border and the header's padding left out), so
    // widening the column widens the preview.
    let shot_w = (f32::from(model.width)
        - f32::from(theme.borders.thin)
        - 2.0 * f32::from(theme.spacing.s12))
    .max(MIN_SHOT_W);

    let on_copy_path = actions.on_file_copy_path.clone();
    let on_reload = actions.on_file_reload.clone();
    let on_copy_content = actions.on_file_copy_content.clone();
    let on_mode = actions.on_file_view_mode.clone();

    let copy_path_btn = IconButton::new(
        "rail-file-copy-path",
        if model.file_path_copied {
            check_icon(theme.green, px(13.0)).into_any_element()
        } else {
            copy_icon(theme.fg_dim, px(13.0)).into_any_element()
        },
    )
    .small()
    .tooltip(if model.file_path_copied {
        t!("shell-rail-file-path-copied")
    } else {
        t!("shell-rail-file-copy-path")
    })
    .on_click(move |_, window, cx| on_copy_path(window, cx));

    let reload_btn = IconButton::new("rail-file-reload", refresh_icon(theme.fg_dim, px(13.0)))
        .small()
        .disabled(viewer.pager().is_loading())
        .tooltip(t!("shell-rail-file-reload"))
        .on_click(move |_, window, cx| on_reload(window, cx));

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
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(theme.spacing.s6)
                        .child(crate::files::drag::attach_external_file_drag(
                            div()
                                .id("rail-file-path")
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_dim)
                                .tooltip(text_tooltip(SharedString::from(path.clone())))
                                .child(SharedString::from(path.clone())),
                            crate::files::drag::absolute_local_path(
                                &path,
                                model.remote_host.is_some(),
                            ),
                            page.is_some_and(|p| matches!(p.kind, PathKind::Dir)),
                            model.remote_host.is_none(),
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .flex_shrink_0()
                                .gap(theme.spacing.s2)
                                .child(copy_path_btn)
                                .child(reload_btn),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(theme.spacing.s6)
                        .when_some(
                            page.filter(|p| p.kind == PathKind::File)
                                .and_then(|_| kind_badge(kind)),
                            |this, badge| {
                                this.child(Chip::new(badge).tone(kind_chip_tone(kind)).mono(true))
                            },
                        )
                        .when(is_doc_preview, |this| {
                            this.child(
                                Chip::new(t!("shell-rail-file-doc-preview"))
                                    .tone(ChipTone::Neutral),
                            )
                        })
                        .child(
                            div()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_faint)
                                .child(status_text),
                        ),
                )
                .when_some(viewer.pager().error().map(str::to_owned), |this, error| {
                    this.child(
                        div()
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.red)
                            .child(error),
                    )
                })
                .when(has_toolbar, |this| {
                    this.child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(theme.spacing.s6)
                            .when(can_render_md, |bar| {
                                bar.child(
                                    SegmentedControl::new(
                                        "rail-file-view-mode",
                                        vec![
                                            SegmentedOption::new(
                                                FileViewMode::Rendered,
                                                t!("shell-rail-file-mode-rendered"),
                                            ),
                                            SegmentedOption::new(
                                                FileViewMode::Source,
                                                t!("shell-rail-file-mode-source"),
                                            ),
                                        ],
                                        viewer.effective_view_mode(),
                                    )
                                    .on_change(move |mode, window, cx| on_mode(*mode, window, cx)),
                                )
                            })
                            .when(can_copy_content, |bar| {
                                let label = if model.file_content_copied {
                                    t!("shell-rail-file-copied")
                                } else if is_multi_page {
                                    t!("shell-rail-file-copy-page")
                                } else {
                                    t!("shell-rail-file-copy")
                                };
                                let icon: AnyElement = if model.file_content_copied {
                                    check_icon(theme.green, px(12.0)).into_any_element()
                                } else {
                                    copy_icon(theme.fg_dim, px(12.0)).into_any_element()
                                };
                                bar.child(
                                    Button::new("rail-file-copy", label)
                                        .small()
                                        .leading_icon(icon)
                                        .on_click(move |_, window, cx| on_copy_content(window, cx)),
                                )
                            })
                            .when(show_nav, |bar| {
                                bar.children(nav_buttons(
                                    "rail-file-nav",
                                    viewer.pager(),
                                    &actions.on_file_nav,
                                ))
                            })
                            .children(outside),
                    )
                })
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
        .child(rail_scroll_view(
            "rail-file-scroll",
            "rail-file-vbar",
            &model.scroll_handle,
            div()
                .p(theme.spacing.s8)
                .flex()
                .flex_col()
                .gap(theme.spacing.s2)
                .children(page.map(|page| render_body(viewer, page, model, actions, cx))),
        ))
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
                        .on_click(move |_, window, cx| {
                            on_preview(url.clone(), Some(path.clone()), window, cx)
                        }),
                ]
            }
            FileKind::Pdf
            | FileKind::Docx
            | FileKind::Pptx
            | FileKind::Xlsx
            | FileKind::Video
            | FileKind::Audio => vec![
                Button::new("rail-file-viewer", t!("shell-rail-file-open-viewer"))
                    .small()
                    .on_click(move |_, _, cx| cx.open_with_system(Path::new(&path))),
            ],
            FileKind::Text | FileKind::Image => vec![
                Button::new("rail-file-editor", t!("shell-rail-file-open-editor"))
                    .small()
                    .on_click(move |_, _, cx| cx.open_with_system(Path::new(&path))),
            ],
        },
    }
}

fn render_body(
    viewer: &FileViewer,
    page: &PathPage,
    model: &RailDetailModel<'_>,
    actions: &RailDetailActions,
    cx: &App,
) -> AnyElement {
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
                let entry_path =
                    format!("{}/{}", page.path.trim_end_matches(['/', '\\']), entry.name);
                let link = file_url(&entry_path);
                let drag_path = crate::files::drag::absolute_local_path(
                    &entry_path,
                    model.remote_host.is_some(),
                );
                let on_open = actions.on_open_link.clone();
                let icon: AnyElement = if entry.dir {
                    folder_icon(theme.fg_dim, px(13.0)).into_any_element()
                } else {
                    file_text_icon(theme.fg_dim, px(13.0)).into_any_element()
                };
                crate::files::drag::attach_external_file_drag(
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
                                .truncate()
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
                        }),
                    drag_path,
                    entry.dir,
                    model.remote_host.is_none(),
                )
                .into_any_element()
            }))
            .into_any_element(),
        PathKind::File if page.binary => {
            let kind = file_kind(&page.path);
            if matches!(
                kind,
                FileKind::Video
                    | FileKind::Audio
                    | FileKind::Pdf
                    | FileKind::Docx
                    | FileKind::Pptx
                    | FileKind::Xlsx
            ) {
                render_binary_card(page, kind, model.remote_host.is_some(), cx)
            } else {
                note(t!("shell-rail-file-not-text", name = file_name(&page.path)))
            }
        }
        PathKind::File if page.text.is_empty() && is_document_preview_path(&page.path) => note(t!(
            "shell-rail-file-doc-empty",
            name = file_name(&page.path)
        )),
        PathKind::File if page.text.is_empty() => note(t!("shell-rail-file-empty-file")),
        PathKind::File => {
            let find_hl = model.find.as_ref().and_then(|f| f.state.to_highlight());
            if let Some(view) = model.file_view.clone() {
                if viewer.effective_view_mode() == FileViewMode::Rendered
                    || is_document_preview_path(&page.path)
                {
                    div()
                        .w_full()
                        .min_w_0()
                        .px(theme.spacing.s8)
                        .py(theme.spacing.s4)
                        .child(view)
                        .into_any_element()
                } else {
                    div().w_full().min_w_0().child(view).into_any_element()
                }
            } else {
                CodeBlock::new(("rail-file-code", page.offset), page.text.clone())
                    .lang_hint(file_name(&page.path).to_owned())
                    .show_header(false)
                    .show_line_numbers(page.offset == 0 && !is_document_preview_path(&page.path))
                    .find_highlight(find_hl)
                    .into_any_element()
            }
        }
    }
}

fn kind_chip_tone(kind: FileKind) -> ChipTone {
    match kind {
        FileKind::Pdf => ChipTone::Red,
        FileKind::Docx => ChipTone::Accent,
        FileKind::Pptx => ChipTone::Yellow,
        FileKind::Xlsx => ChipTone::Green,
        FileKind::Video | FileKind::Audio => ChipTone::Cyan,
        FileKind::Text | FileKind::Image | FileKind::Html => ChipTone::Neutral,
    }
}

fn render_binary_card(page: &PathPage, kind: FileKind, remote: bool, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let badge = kind_badge(kind).unwrap_or("FILE");
    let label = kind_label(kind).unwrap_or_else(|| badge.to_owned());
    let size = crate::app::output_viewer::format_bytes(page.total_bytes);
    let drag_path = crate::files::drag::absolute_local_path(&page.path, remote);
    let card = div()
        .id("rail-file-binary-card")
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s12)
        .p(theme.spacing.s12)
        .rounded(theme.radii.md)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.surface)
        .child(
            div()
                .flex_shrink_0()
                .min_w(px(44.0))
                .h(px(40.0))
                .px(theme.spacing.s6)
                .rounded(theme.radii.sm)
                .border(theme.borders.thin)
                .border_color(theme.line_strong)
                .bg(theme.surface_2)
                .flex()
                .items_center()
                .justify_center()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_dim)
                .child(badge),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(theme.spacing.s2)
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .truncate()
                        .text_size(theme.font_sizes.fs_12)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_strong)
                        .child(file_name(&page.path).to_owned()),
                )
                .child(
                    div()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_dim)
                        .child(format!("{size} · {label}")),
                ),
        );
    crate::files::drag::attach_external_file_drag(card, drag_path, false, !remote)
        .into_any_element()
}
