//! The chip and the expanded body of a call that ran in the background.
//!
//! The call is recorded as `Backgrounded` and never changes; the task it started reports its
//! own end (`TaskOutcome`), and the row follows it. While the task runs the body is live:
//! a progress bar and where the result will arrive. Once it ended the body is the result: the
//! outcome, then the last of what the task printed (bounded, JSON blocks drawn as code), with
//! `Open log` for the rest.

use gpui::prelude::*;
use gpui::{AnyElement, App, ElementId, ScrollHandle, div, px};
use pled_harness_i18n::t;
use pled_harness_types::{TaskOutcome, TaskStatus};

use crate::app::{TaskTail, TaskTailState};
use crate::theme::ActiveTheme as _;
use crate::widgets::log_view::{log_elements, split_json_blocks};
use crate::widgets::scrollbar::contain_scroll;
use crate::widgets::{Button, ChipTone, Scrollbar};

use super::ansi::{MAX_EXPANDED_BYTES, MAX_EXPANDED_LINES, cap_output, strip_ansi};
use super::model::BackgroundTaskMeta;
use super::tool_row::{IdHandler, short_task_id};

/// How a background task ended, as `TaskOutcome::label` words it, in the UI language.
pub(super) fn outcome_label(outcome: &TaskOutcome) -> String {
    match (outcome.status, outcome.exit_code) {
        (TaskStatus::Running, _) => t!("transcript-task-running"),
        (TaskStatus::Killed, _) => t!("transcript-task-killed"),
        (TaskStatus::Failed, None) if outcome.timed_out => t!("transcript-task-timed-out"),
        (TaskStatus::Completed | TaskStatus::Failed, Some(code)) => {
            t!("transcript-task-exit", code = code)
        }
        (TaskStatus::Completed, None) => t!("transcript-task-done"),
        (TaskStatus::Failed, None) => t!("transcript-task-failed"),
    }
}

/// The chip of a backgrounded call: `task 14 · running`, then how the task
/// ended (`task 14 · exit 0`, `exit 1`, `killed`) in the matching tone.
pub(super) fn background_chip(task: &BackgroundTaskMeta) -> (ChipTone, String) {
    let tid = short_task_id(&task.id);
    match task.outcome {
        None => {
            let suffix = task
                .progress_percent
                .map(|p| format!("{p}%"))
                .unwrap_or_else(|| t!("transcript-task-running"));
            (ChipTone::Cyan, format!("{tid} · {suffix}"))
        }
        Some(outcome) => {
            let tone = match outcome.status {
                TaskStatus::Completed => ChipTone::Green,
                TaskStatus::Failed => ChipTone::Red,
                TaskStatus::Killed => ChipTone::Yellow,
                TaskStatus::Running => ChipTone::Cyan,
            };
            (tone, format!("{tid} · {}", outcome_label(&outcome)))
        }
    }
}

/// What the body of a backgrounded call shows.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum BackgroundBody<'a> {
    /// The task runs: progress, no result yet.
    Live,
    /// The task ended: how, and what it printed.
    Ended {
        outcome: String,
        output: EndedOutput<'a>,
    },
}

/// What an ended task's output section shows.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum EndedOutput<'a> {
    /// The tail has not arrived yet.
    Loading,
    /// The task printed nothing.
    Empty,
    /// The daemon could not return the task's output (evicted, missing, or disconnected).
    Unavailable,
    /// The last of its output; `cut` when earlier output exists.
    Text { text: &'a str, cut: bool },
}

pub(super) fn background_body(task: &BackgroundTaskMeta) -> BackgroundBody<'_> {
    let Some(outcome) = task.outcome.filter(|o| o.status != TaskStatus::Running) else {
        return BackgroundBody::Live;
    };
    let output = match &task.tail {
        None => EndedOutput::Loading,
        Some(TaskTailState::Unavailable(_)) => EndedOutput::Unavailable,
        Some(TaskTailState::Loaded(TaskTail { text, .. })) if text.trim().is_empty() => {
            EndedOutput::Empty
        }
        Some(TaskTailState::Loaded(TaskTail { text, cut })) => {
            EndedOutput::Text { text, cut: *cut }
        }
    };
    BackgroundBody::Ended {
        outcome: outcome_label(&outcome),
        output,
    }
}

pub(super) fn render_background_body(
    id: &ElementId,
    task: &BackgroundTaskMeta,
    on_open_task: Option<IdHandler>,
    bg_scroll: ScrollHandle,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let task_id = task.id.clone();
    let short_id = short_task_id(&task.id);
    let open_log = on_open_task.map(|handler| {
        Button::new((id.clone(), "open-log"), t!("transcript-task-open-log"))
            .small()
            .on_click(move |_ev, window, cx| handler(&task_id, window, cx))
    });

    let (headline, ended) = match background_body(task) {
        BackgroundBody::Live => (t!("transcript-task-live-headline", task = &short_id), None),
        BackgroundBody::Ended { outcome, output } => (
            t!(
                "transcript-task-ended-headline",
                task = &short_id,
                outcome = &outcome
            ),
            Some(output),
        ),
    };

    let headline_row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .w_full()
        .min_w_0()
        .gap(theme.spacing.s8)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(theme.font_sizes.fs_13)
                .text_color(theme.fg)
                .child(headline),
        );

    let body = div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .px(theme.spacing.s12)
        .py(theme.spacing.s8);

    let Some(output) = ended else {
        // Live: the progress look, and the way to the log.
        let pct = f32::from(task.progress_percent.unwrap_or(0).min(100)) / 100.0;
        return body
            .child(headline_row)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .child(
                        div()
                            .flex_1()
                            .h(px(4.0))
                            .rounded(theme.radii.xs)
                            .bg(theme.line)
                            .overflow_hidden()
                            .child(div().h_full().w(gpui::relative(pct)).bg(theme.fg_dim)),
                    )
                    .when_some(task.progress_label.clone(), |this, label| {
                        this.child(
                            div()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_dim)
                                .child(label),
                        )
                    })
                    .children(open_log),
            )
            .into_any_element();
    };

    let note = |text: String| {
        div()
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg_faint)
            .child(text)
            .into_any_element()
    };
    let output_el = match output {
        EndedOutput::Loading => note(t!("transcript-task-output-loading")),
        EndedOutput::Empty => note(t!("transcript-task-output-empty")),
        EndedOutput::Unavailable => note(t!("transcript-task-output-unavailable")),
        EndedOutput::Text { text, cut } => {
            let clean = strip_ansi(text);
            let capped = cap_output(&clean, MAX_EXPANDED_LINES, MAX_EXPANDED_BYTES);
            let lines: Vec<String> = capped.text.lines().map(str::to_owned).collect();
            let segments = split_json_blocks(&lines);
            div()
                .flex()
                .flex_col()
                .gap(theme.spacing.s4)
                .when(cut, |this| {
                    this.child(
                        div()
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(t!("transcript-task-output-cut")),
                    )
                })
                .child(
                    div()
                        .relative()
                        .w_full()
                        .rounded(theme.radii.sm)
                        .border(theme.borders.thin)
                        .border_color(theme.line)
                        .bg(theme.surface)
                        .overflow_hidden()
                        .child(
                            div()
                                .id((id.clone(), "bg-output"))
                                .w_full()
                                .max_h(px(320.0))
                                .overflow_y_scroll()
                                .track_scroll(&bg_scroll)
                                .on_scroll(contain_scroll(bg_scroll.clone()))
                                .child(
                                    div()
                                        .w_full()
                                        .p(theme.spacing.s6)
                                        .flex()
                                        .flex_col()
                                        .children(log_elements(
                                            &(id.clone(), "bg-log").into(),
                                            &lines,
                                            segments,
                                            cx,
                                        )),
                                ),
                        )
                        .child(Scrollbar::vertical(
                            (id.clone(), "bg-output-bar"),
                            bg_scroll,
                        )),
                )
                .into_any_element()
        }
    };

    body.child(headline_row.children(open_log))
        .child(output_el)
        .into_any_element()
}

#[cfg(test)]
#[path = "tool_row_background_tests.rs"]
mod tool_row_background_tests;
