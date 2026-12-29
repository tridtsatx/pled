//! Kind-specific expanded body views (file patches, background tasks, search matches, lists).

use gpui::prelude::*;
use gpui::{AnyElement, App, ElementId, Hsla, Pixels, StyledText, div, px};
use pled_harness_i18n::t;

use crate::icons::{
    file_plus_icon, file_text_icon, folder_icon, globe_icon, hierarchy_icon, pencil_icon,
    plug_icon, search_icon, terminal_icon,
};
use crate::theme::ActiveTheme as _;
use crate::widgets::code_block::line_syntax_highlights;
use crate::widgets::{Chip, ChipTone, Diff};

use super::ansi::MAX_EXPANDED_LINES;
use super::model::{ToolKind, ToolPatch};
use super::parsers::search::{SearchResults, lex_search_group};

/// The texts a patch's diff is computed from: always the whole snapshots, never a line-capped
/// prefix. Capping each side (as plain output is) drops every change past the cap and leaves
/// identical prefixes, i.e. a `+0 -0` diff. The daemon already bounds each side
/// (`PATCH_SIDE_CAP_BYTES`) and the diff widget folds unchanged context, so this stays bounded.
pub(super) fn patch_diff_texts(patch: &ToolPatch) -> (&str, &str) {
    (
        patch.before.as_deref().unwrap_or(""),
        patch.after.as_deref().unwrap_or(""),
    )
}

pub(super) fn render_patches_view(id: &ElementId, patches: &[ToolPatch], cx: &App) -> AnyElement {
    let theme = cx.theme();
    let patch_els =
        patches.iter().enumerate().map(|(ix, patch)| {
            if patch.binary {
                return div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .min_w_0()
                    .gap(theme.spacing.s8)
                    .px(theme.spacing.s12)
                    .py(theme.spacing.s8)
                    .rounded(theme.radii.md)
                    .border(theme.borders.thin)
                    .border_color(theme.line)
                    .bg(theme.bg_side)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.fg_strong)
                            .child(patch.path.clone()),
                    )
                    .child(div().flex_shrink_0().child(
                        Chip::new(t!("transcript-tool-binary-file")).tone(ChipTone::Neutral),
                    ))
                    .into_any_element();
            }
            let (before, after) = patch_diff_texts(patch);
            Diff::from_texts(
                (id.clone(), format!("patch-{ix}")),
                before.to_owned(),
                after.to_owned(),
            )
            .file_path(patch.path.clone())
            .max_height(px(320.0))
            .into_any_element()
        });

    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(theme.spacing.s8)
        .p(theme.spacing.s8)
        .children(patch_els)
        .into_any_element()
}

/// Search hits grouped by file: the path heading plain, line numbers dimmed (context rows
/// fainter than hits), and each row's code highlighted by the language of its file.
pub(super) fn render_search_groups(results: SearchResults, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let mut budget = MAX_EXPANDED_LINES;
    let mut file_els = Vec::new();

    for group in results.groups {
        if budget == 0 {
            break;
        }
        let tokens = lex_search_group(&group);
        let mut match_els = Vec::new();
        for (m, tokens) in group.matches.into_iter().zip(tokens) {
            if budget == 0 {
                break;
            }
            budget = budget.saturating_sub(1);
            if m.gap_before {
                match_els.push(
                    div()
                        .w(px(32.0))
                        .flex()
                        .justify_end()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child("⋯"),
                );
            }
            let highlights = line_syntax_highlights(m.text.len(), &tokens, theme);
            // An empty StyledText lays out zero-height; a blank context row keeps its line.
            let text = if m.text.is_empty() {
                " ".to_owned()
            } else {
                m.text
            };
            match_els.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s12)
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_12)
                    .child(
                        div()
                            .w(px(32.0))
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .text_color(if m.is_match {
                                theme.fg_dim
                            } else {
                                theme.fg_faint
                            })
                            .child(m.line_number.to_string()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_color(theme.fg)
                            .truncate()
                            .child(StyledText::new(text).with_highlights(highlights)),
                    ),
            );
        }
        file_els.push(
            div()
                .flex()
                .flex_col()
                .w_full()
                .min_w_0()
                .gap(theme.spacing.s2)
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg)
                        .child(group.path),
                )
                .children(match_els),
        );
    }

    let notes = (!results.notes.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .font_family(theme.fonts.mono.clone())
            .text_size(theme.font_sizes.fs_11)
            .text_color(theme.fg_faint)
            .children(results.notes)
    });

    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(theme.spacing.s8)
        .px(theme.spacing.s12)
        .py(theme.spacing.s8)
        .children(file_els)
        .children(notes)
        .into_any_element()
}

pub(super) fn render_list_grid(entries: Vec<String>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap_x(theme.spacing.s16)
        .gap_y(theme.spacing.s2)
        .px(theme.spacing.s12)
        .py(theme.spacing.s8)
        .font_family(theme.fonts.mono.clone())
        .text_size(theme.font_sizes.fs_12)
        .text_color(theme.fg)
        .children(
            entries
                .into_iter()
                .take(MAX_EXPANDED_LINES)
                .map(|name| div().min_w_0().max_w_full().truncate().child(name)),
        )
        .into_any_element()
}

/// Returns the vector icon matching a tool's [`ToolKind`].
pub(super) fn tool_kind_icon(
    kind: ToolKind,
    is_new_file: bool,
    color: Hsla,
    size: Pixels,
) -> AnyElement {
    match kind {
        ToolKind::Search => search_icon(color, size).into_any_element(),
        ToolKind::Read => file_text_icon(color, size).into_any_element(),
        ToolKind::List => folder_icon(color, size).into_any_element(),
        ToolKind::Bash => terminal_icon(color, size).into_any_element(),
        ToolKind::Edit => {
            if is_new_file {
                file_plus_icon(color, size).into_any_element()
            } else {
                pencil_icon(color, size).into_any_element()
            }
        }
        ToolKind::Web => globe_icon(color, size).into_any_element(),
        ToolKind::Agent => hierarchy_icon(color, size).into_any_element(),
        ToolKind::Mcp => plug_icon(color, size).into_any_element(),
        ToolKind::Other => terminal_icon(color, size).into_any_element(),
    }
}
