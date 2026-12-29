//! Background Task detail and touched-file Diff detail views for the Activity rail.

use gpui::prelude::*;
use gpui::{AnyElement, App, SharedString, div};
use pled_harness_app::state::PanelTarget;
use pled_harness_i18n::t;
use pled_harness_types::{TaskId, TaskStatus};

use crate::theme::ActiveTheme as _;
use crate::widgets::{Button, ButtonSize, ButtonVariant, Diff, SegmentedControl, SegmentedOption};

use super::rail::rail_scroll_view;
use super::rail_detail::{RailDetailActions, RailDetailModel, TaskLogFilter, detail_kv};
use super::rail_task_meter::task_meter;
use crate::widgets::log_view::{
    LogSegment, is_problem_line, log_elements_with_find, split_json_blocks,
};
use crate::widgets::progress_bar::progress_bar;

pub(super) fn render_task_detail(
    task_id: &TaskId,
    model: &RailDetailModel<'_>,
    actions: &RailDetailActions,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let info = model.rail.tasks.iter().find(|t| &t.id == task_id);
    let target = PanelTarget::Task(task_id.clone());
    let all_lines = model.panel.owned_lines(&target).unwrap_or(&[]);
    // `All` shows the output as it is, its JSON blocks as code; `Problems` is
    // a filter over single lines, which would cut a block apart.
    let segments = match model.task_filter {
        TaskLogFilter::All => split_json_blocks(all_lines),
        TaskLogFilter::Problems => all_lines
            .iter()
            .enumerate()
            .filter(|(_, line)| is_problem_line(line))
            .map(|(ix, _)| LogSegment::Text(ix..ix + 1))
            .collect(),
    };

    let on_filter = actions.on_set_task_filter.clone();
    let on_kill = actions.on_kill_task.clone();
    let on_ack = actions.on_ack_task.clone();
    let kill_id = task_id.clone();
    let ack_id = task_id.clone();
    let find_hl = model.find.as_ref().and_then(|f| f.state.to_highlight());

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
                .when_some(info, |this, task| {
                    let status_text = match task.status {
                        TaskStatus::Running => t!("shell-rail-task-status-running"),
                        TaskStatus::Completed => t!("shell-rail-task-status-completed"),
                        TaskStatus::Failed => t!("shell-rail-task-status-failed"),
                        TaskStatus::Killed => t!("shell-rail-task-status-killed"),
                    };
                    let meter = task_meter(task);
                    this.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .p(theme.spacing.s8)
                            .rounded(theme.radii.sm)
                            .bg(theme.surface)
                            .border(theme.borders.thin)
                            .border_color(theme.line)
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_strong)
                            .child(task.command.clone()),
                    )
                    .child(detail_kv(t!("shell-rail-kv-status"), status_text, cx))
                    .when_some(
                        task.progress.as_ref().and_then(|p| p.short_label()),
                        |this, label| {
                            this.child(detail_kv(t!("shell-rail-kv-progress"), label, cx))
                        },
                    )
                    .when_some(meter.fraction(), |this, fraction| {
                        this.child(progress_bar(fraction, cx))
                    })
                    .child(detail_kv(
                        t!("shell-rail-kv-errors-warnings"),
                        format!("{} / {}", task.errors, task.warnings),
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(theme.spacing.s6)
                            .child(
                                SegmentedControl::new(
                                    "rail-task-filter",
                                    vec![
                                        SegmentedOption::new(
                                            TaskLogFilter::All,
                                            t!("shell-rail-task-filter-all"),
                                        ),
                                        SegmentedOption::new(
                                            TaskLogFilter::Problems,
                                            t!("shell-rail-task-filter-problems"),
                                        ),
                                    ],
                                    model.task_filter,
                                )
                                .on_change(move |val, window, cx| on_filter(*val, window, cx)),
                            )
                            .when(task.status == TaskStatus::Running, |d| {
                                let k_id = kill_id.clone();
                                let kill_cb = on_kill.clone();
                                d.child(
                                    Button::new("rail-task-kill-btn", t!("shell-rail-task-kill"))
                                        .variant(ButtonVariant::Danger)
                                        .size(ButtonSize::Sm)
                                        .on_click(move |_, window, cx| {
                                            kill_cb(k_id.clone(), window, cx);
                                        }),
                                )
                            })
                            .when(task.is_failed_unacked(), |d| {
                                let a_id = ack_id.clone();
                                let ack_cb = on_ack.clone();
                                d.child(
                                    Button::new("rail-task-ack-btn", t!("shell-rail-task-ack"))
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Sm)
                                        .on_click(move |_, window, cx| {
                                            ack_cb(a_id.clone(), window, cx);
                                        }),
                                )
                            }),
                    )
                }),
        )
        .child(rail_scroll_view(
            "rail-task-log-scroll",
            "rail-task-log-vbar",
            &model.scroll_handle,
            div()
                .p(theme.spacing.s8)
                .flex()
                .flex_col()
                .gap(theme.spacing.s2)
                .when(segments.is_empty(), |this| {
                    this.child(
                        div()
                            .p(theme.spacing.s6)
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.fg_faint)
                            .child(t!("shell-rail-task-no-output")),
                    )
                })
                .children(log_elements_with_find(
                    &gpui::ElementId::Name(
                        format!(
                            "rail-task-log-{}-{}",
                            task_id,
                            match model.task_filter {
                                TaskLogFilter::All => "all",
                                TaskLogFilter::Problems => "problems",
                            }
                        )
                        .into(),
                    ),
                    all_lines,
                    segments,
                    find_hl.as_ref(),
                    cx,
                )),
        ))
        .into_any_element()
}

pub(super) fn render_file_diff_detail(
    path: &str,
    model: &RailDetailModel<'_>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let row = model.files.rows.iter().find(|r| r.path == path);
    let patch = model
        .panel
        .diff
        .as_ref()
        .filter(|d| d.path == path)
        .and_then(|d| d.patch.as_deref());
    // The reply for this path is in once `panel.diff` names it; before that the
    // panel is loading, not empty.
    let loaded = model.panel.diff.as_ref().filter(|d| d.path == path);
    let placeholder = diff_placeholder(loaded.is_some(), loaded.and_then(|d| d.note.as_deref()));
    let find_hl = model.find.as_ref().and_then(|f| f.state.to_highlight());

    rail_scroll_view(
        "rail-file-diff-scroll",
        "rail-file-diff-vbar",
        &model.scroll_handle,
        div()
            .p(theme.spacing.s12)
            .flex()
            .flex_col()
            .gap(theme.spacing.s8)
            .when_some(row, |this, file| {
                this.child(detail_kv(
                    t!("shell-rail-diff-touched"),
                    t!(
                        "shell-rail-diff-ops",
                        count = file.count,
                        added = file.added,
                        removed = file.removed
                    ),
                    cx,
                ))
            })
            .when_some(patch, |this, unified| {
                this.child(
                    Diff::from_unified(
                        SharedString::from(format!("rail-diff-{path}")),
                        unified.to_owned(),
                    )
                    .lang_hint(SharedString::from(path.to_owned()))
                    .find_highlight(find_hl),
                )
            })
            .when(patch.is_none(), |this| {
                this.child(
                    div()
                        .p(theme.spacing.s8)
                        .rounded(theme.radii.sm)
                        .border(theme.borders.thin)
                        .border_color(theme.line)
                        .bg(theme.surface)
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(placeholder),
                )
            }),
    )
    .into_any_element()
}

/// What the diff panel says while it has no patch: still loading, the reason the
/// reply carries (not a repo, outside the worktree), or that nothing changed.
fn diff_placeholder(loaded: bool, note: Option<&str>) -> String {
    match (loaded, note) {
        (false, _) => t!("shell-rail-diff-loading"),
        (true, Some(note)) => note.to_owned(),
        (true, None) => t!("shell-rail-diff-empty"),
    }
}

#[cfg(test)]
#[path = "rail_task_diff_tests.rs"]
mod rail_task_diff_tests;
