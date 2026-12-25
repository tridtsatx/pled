//! What a background task shows of its progress in the rail: a determinate bar
//! when a percent is known, the label alone otherwise (a throughput such as
//! `≈ 42 MB/s`, a message), nothing when there is nothing to say. Pure, so the
//! states are tested without a window; none of them animates.

use pled_harness_i18n::t;
use pled_harness_types::{TaskInfo, TaskStatus};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum TaskMeter {
    /// A bar at `fraction` (0..=1) and the text next to it.
    Bar { fraction: f32, label: String },
    /// Text only.
    Label(String),
    /// Nothing known.
    Idle,
}

impl TaskMeter {
    /// The text on the row's right, whatever the meter.
    pub(super) fn label(&self) -> &str {
        match self {
            Self::Bar { label, .. } | Self::Label(label) => label,
            Self::Idle => "",
        }
    }

    pub(super) fn fraction(&self) -> Option<f32> {
        match self {
            Self::Bar { fraction, .. } => Some(*fraction),
            Self::Label(_) | Self::Idle => None,
        }
    }
}

pub(super) fn task_meter(task: &TaskInfo) -> TaskMeter {
    let progress = task.progress.as_ref();
    match task.status {
        TaskStatus::Running => {
            let label = progress.and_then(|p| p.short_label());
            match (progress.and_then(|p| p.percent_known()), label) {
                (Some(percent), label) => TaskMeter::Bar {
                    fraction: percent / 100.0,
                    label: label.unwrap_or_else(|| format!("{}%", percent.round() as u32)),
                },
                (None, Some(label)) => TaskMeter::Label(label),
                (None, None) => TaskMeter::Idle,
            }
        }
        // Over: a bar or the last progress ("15/16") would be a lie about the end;
        // the outcome is what counts.
        TaskStatus::Killed => TaskMeter::Label(
            task.exit_code
                .map_or_else(|| t!("transcript-task-killed"), exit_text),
        ),
        TaskStatus::Completed => TaskMeter::Label(
            task.exit_code
                .map_or_else(|| t!("transcript-task-done"), exit_text),
        ),
        TaskStatus::Failed => TaskMeter::Label(match task.exit_code {
            Some(code) => exit_text(code),
            None if task.timed_out => t!("transcript-task-timed-out"),
            None => t!("transcript-task-failed"),
        }),
    }
}

fn exit_text(code: i32) -> String {
    t!("shell-rail-task-exit-code", code = code)
}

#[cfg(test)]
#[path = "rail_task_meter_tests.rs"]
mod rail_task_meter_tests;
