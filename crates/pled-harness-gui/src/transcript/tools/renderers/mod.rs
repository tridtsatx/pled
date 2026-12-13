//! GPUI element renderers for structured command outputs (`CommandOutput`).

mod diagnostics_view;
mod tests_view;

use gpui::prelude::*;
use gpui::{AnyElement, App, ElementId, FontWeight, Hsla, Window, div, px};
use pled_harness_i18n::t;

use crate::icons::{arrow_down_icon, arrow_up_icon, git_branch_icon};
use crate::theme::ActiveTheme as _;
use crate::widgets::{Chip, ChipTone, Diff};

use super::ansi::MAX_EXPANDED_LINES;
use super::parsers::{
    CommandOutput, GitDiffView, GitLogView, GitPathStatus, GitStatusEntry, GitStatusView,
};

const MAX_RENDERED_DIFF_FILES: usize = 16;

/// Renders a parsed [`CommandOutput`] into a GPUI element.
pub fn render_command_output(
    id: &ElementId,
    output: &CommandOutput,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    match output {
        CommandOutput::Tests(v) => tests_view::render_tests_view(id, v, window, cx),
        CommandOutput::Diagnostics(v) => {
            diagnostics_view::render_diagnostics_view(id, v, window, cx)
        }
        CommandOutput::GitStatus(v) => render_git_status_view(v, cx),
        CommandOutput::GitLog(v) => render_git_log_view(v, cx),
        CommandOutput::GitDiff(v) => render_git_diff_view(id, v, cx),
    }
}

pub(super) fn summary_bar(left: Vec<AnyElement>, right: Vec<AnyElement>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(theme.spacing.s8)
        .min_h(px(34.0))
        .px(theme.spacing.s12)
        .py(theme.spacing.s4)
        .border_b(theme.borders.thin)
        .border_color(theme.line)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(theme.spacing.s12)
                .children(left),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s8)
                .children(right),
        )
        .into_any_element()
}

pub(super) fn stat_badge(
    icon: impl IntoElement,
    label: String,
    color: Hsla,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s4)
        .text_size(theme.font_sizes.fs_13)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .child(icon)
        .child(label)
        .into_any_element()
}

pub(super) fn truncated_notice(label: String, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .px(theme.spacing.s12)
        .py(theme.spacing.s6)
        .border_t(theme.borders.thin)
        .border_color(theme.line)
        .font_family(theme.fonts.mono.clone())
        .text_size(theme.font_sizes.fs_11)
        .text_color(theme.fg_faint)
        .child(label)
        .into_any_element()
}

fn split_dir_and_name(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some((dir, file)) => (dir, file),
        None => ("", path),
    }
}

fn render_git_status_view(v: &GitStatusView, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let total_paths = v.staged.len() + v.unstaged.len() + v.untracked.len();

    let mut left = vec![stat_badge(
        git_branch_icon(theme.fg_dim, px(14.0)),
        v.branch.clone(),
        theme.fg_strong,
        cx,
    )];
    if v.ahead > 0 {
        let up = v.upstream.as_deref().unwrap_or("upstream");
        left.push(stat_badge(
            arrow_up_icon(theme.cyan, px(13.0)),
            t!("transcript-git-ahead", count = v.ahead, upstream = up),
            theme.cyan,
            cx,
        ));
    }
    if v.behind > 0 {
        let up = v.upstream.as_deref().unwrap_or("upstream");
        left.push(stat_badge(
            arrow_down_icon(theme.yellow, px(13.0)),
            t!("transcript-git-behind", count = v.behind, upstream = up),
            theme.yellow,
            cx,
        ));
    }
    if v.truncated {
        left.push(
            Chip::new(t!("transcript-chip-truncated"))
                .tone(ChipTone::Yellow)
                .into_any_element(),
        );
    }

    let right = vec![
        div()
            .font_family(theme.fonts.mono.clone())
            .text_size(theme.font_sizes.fs_11)
            .text_color(theme.fg_faint)
            .child(t!("transcript-git-paths", count = total_paths))
            .into_any_element(),
    ];

    let mut budget = MAX_EXPANDED_LINES;
    let sections: Vec<AnyElement> = [
        (t!("transcript-git-section-staged"), &v.staged),
        (t!("transcript-git-section-unstaged"), &v.unstaged),
        (t!("transcript-git-section-untracked"), &v.untracked),
    ]
    .into_iter()
    .filter(|(_, list)| !list.is_empty())
    .filter_map(|(title, list)| render_git_status_section(title, list, &mut budget, cx))
    .collect();

    div()
        .flex()
        .flex_col()
        .w_full()
        .child(summary_bar(left, right, cx))
        .when(sections.is_empty(), |this| {
            this.child(
                div()
                    .px(theme.spacing.s12)
                    .py(theme.spacing.s8)
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_dim)
                    .child(t!("transcript-git-clean")),
            )
        })
        .when(!sections.is_empty(), |this| {
            this.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(theme.spacing.s16)
                    .px(theme.spacing.s12)
                    .py(theme.spacing.s8)
                    .children(sections),
            )
        })
        .into_any_element()
}

fn render_git_status_section(
    title: String,
    list: &[GitStatusEntry],
    budget: &mut usize,
    cx: &App,
) -> Option<AnyElement> {
    if *budget == 0 {
        return None;
    }
    let theme = cx.theme();
    let mut rows = Vec::new();
    for entry in list {
        if *budget == 0 {
            break;
        }
        *budget = budget.saturating_sub(1);
        let st_color = match entry.status {
            GitPathStatus::Modified => theme.yellow,
            GitPathStatus::Added => theme.green,
            GitPathStatus::Deleted | GitPathStatus::Unmerged => theme.red,
            GitPathStatus::Renamed | GitPathStatus::Copied | GitPathStatus::TypeChanged => {
                theme.cyan
            }
            GitPathStatus::Untracked => theme.fg_dim,
        };
        let (dir, name) = split_dir_and_name(&entry.path);
        rows.push(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s8)
                .min_h(px(22.0))
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_12)
                .child(
                    div()
                        .w(px(14.0))
                        .flex_shrink_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(st_color)
                        .child(entry.status.short_code()),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .when(!dir.is_empty(), |this| {
                            this.child(div().text_color(theme.fg_dim).child(format!("{dir}/")))
                        })
                        .child(div().text_color(theme.fg_strong).child(name.to_owned())),
                ),
        );
    }

    Some(
        div()
            .flex()
            .flex_col()
            .min_w(px(220.0))
            .flex_1()
            .gap(theme.spacing.s2)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s6)
                    .pb(theme.spacing.s2)
                    .text_size(theme.font_sizes.fs_12)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.fg_dim)
                    .child(title)
                    .child(
                        div()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(list.len().to_string()),
                    ),
            )
            .children(rows)
            .into_any_element(),
    )
}

fn render_git_log_view(v: &GitLogView, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let shown = v.commits.len().min(MAX_EXPANDED_LINES);
    let omitted = v.commits.len().saturating_sub(shown);

    let rows = v.commits.iter().take(shown).map(|c| {
        let ref_chips = c.refs.iter().map(|r| {
            let tone = if r.contains("HEAD") {
                ChipTone::Cyan
            } else {
                ChipTone::Neutral
            };
            Chip::new(r.clone()).tone(tone).mono(true)
        });

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s12)
            .min_h(theme.layout.row_h)
            .px(theme.spacing.s12)
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.accent_text)
                    .child(c.hash.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(theme.font_sizes.fs_13)
                    .text_color(theme.fg_strong)
                    .truncate()
                    .child(c.subject.clone()),
            )
            .children(ref_chips)
            .when_some(c.author.clone(), |this, author| {
                this.child(
                    div()
                        .flex_shrink_0()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(author),
                )
            })
            .when_some(c.date.clone(), |this, date| {
                this.child(
                    div()
                        .flex_shrink_0()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child(date),
                )
            })
    });

    div()
        .flex()
        .flex_col()
        .w_full()
        .py(theme.spacing.s4)
        .children(rows)
        .when(omitted > 0 || v.truncated, |this| {
            let note = if omitted > 0 {
                t!("transcript-git-log-omitted", count = omitted)
            } else {
                t!("transcript-git-log-truncated")
            };
            this.child(truncated_notice(note, cx))
        })
        .into_any_element()
}

fn render_git_diff_view(id: &ElementId, v: &GitDiffView, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let shown = v.files.len().min(MAX_RENDERED_DIFF_FILES);
    let omitted = v.files.len().saturating_sub(shown);

    let file_views = v.files.iter().take(shown).enumerate().map(|(ix, file)| {
        if file.is_binary {
            return div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px(theme.spacing.s12)
                .py(theme.spacing.s8)
                .rounded(theme.radii.md)
                .border(theme.borders.thin)
                .border_color(theme.line)
                .bg(theme.bg_side)
                .child(
                    div()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_strong)
                        .child(file.path.clone()),
                )
                .child(Chip::new(t!("transcript-git-binary-changed")).tone(ChipTone::Neutral))
                .into_any_element();
        }

        Diff::from_unified((id.clone(), format!("git-diff-{ix}")), file.patch.clone())
            .file_path(file.path.clone())
            .max_height(px(320.0))
            .into_any_element()
    });

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .p(theme.spacing.s8)
        .w_full()
        .children(file_views)
        .when(omitted > 0 || v.truncated, |this| {
            let note = if omitted > 0 {
                t!("transcript-git-diff-omitted", count = omitted)
            } else {
                t!("transcript-git-diff-truncated")
            };
            this.child(truncated_notice(note, cx))
        })
        .into_any_element()
}
