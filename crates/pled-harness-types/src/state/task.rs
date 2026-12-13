//! Background task status, progress and labels.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::limits::{
    ID_MAX_CHARS, LimitError, NAME_MAX_CHARS, PATH_MAX_BYTES, TEXT_MAX_CHARS, TITLE_MAX_CHARS,
    check_bytes, check_chars, truncate_chars,
};
use crate::ids::{AgentId, SessionId, TaskId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Running,
    Completed,
    Failed,
    Killed,
}

impl TaskStatus {
    pub fn is_terminal(self) -> bool {
        !matches!(self, TaskStatus::Running)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgressSource {
    /// The agent reported it through the `bg` tool.
    Reported,
    /// Parsed from the process output by a known pattern.
    Parsed,
    /// Measured from the task's process tree (bytes per second), for a task whose
    /// output carries no progress of its own. Replaced by any other source.
    Measured,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TaskProgress {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub source: ProgressSource,
    pub updated_at_ms: u64,
}

impl TaskProgress {
    /// Counts win over a conflicting percent (port of jcode's normalize).
    pub fn normalize(mut self) -> Self {
        if let (Some(current), Some(total)) = (self.current, self.total)
            && total > 0
        {
            self.percent = Some(((current as f64 / total as f64) * 100.0) as f32);
        }
        self.percent = self.percent.map(|p| p.clamp(0.0, 100.0));
        self
    }

    /// How far along it is, 0..=100, when a number is known: the percent, or
    /// `current/total` made into one. A message-only progress has none.
    pub fn percent_known(&self) -> Option<f32> {
        let from_counts = match (self.current, self.total) {
            (Some(current), Some(total)) if total > 0 => {
                Some((current as f64 / total as f64 * 100.0) as f32)
            }
            _ => None,
        };
        self.percent.or(from_counts).map(|p| p.clamp(0.0, 100.0))
    }

    /// `214/380` or `60%` or the message.
    pub fn short_label(&self) -> Option<String> {
        if let (Some(current), Some(total)) = (self.current, self.total) {
            return Some(format!("{current}/{total}"));
        }
        if let Some(percent) = self.percent {
            return Some(format!("{}%", percent.round() as u32));
        }
        self.message.clone()
    }

    /// Whether the progress line is within the caps of the session DTOs.
    pub fn validate(&self) -> Result<(), LimitError> {
        check_chars(
            "progress message",
            self.message.as_deref().unwrap_or(""),
            TITLE_MAX_CHARS,
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TaskInfo {
    pub id: TaskId,
    pub session: SessionId,
    pub owner: AgentId,
    /// Short display label, e.g. `cargo build`.
    pub label: String,
    pub command: String,
    pub cwd: PathBuf,
    pub status: TaskStatus,
    /// True once the task outlived its foreground wait or was started with `background: true`.
    pub backgrounded: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub started_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<TaskProgress>,
    pub warnings: u32,
    pub errors: u32,
    pub output_path: PathBuf,
    pub output_bytes: u64,
    /// A failed task keeps the red counter until acknowledged (opened or `AckTask`).
    pub acked: bool,
    /// The task's own timeout (`TaskSpec::timeout`) fired and killed it; its
    /// `exit_code` is then `None`. Live state of the foreground call that
    /// reports it: the store does not keep it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub timed_out: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl TaskInfo {
    pub fn duration_ms(&self, now_ms: u64) -> u64 {
        self.ended_at_ms
            .unwrap_or(now_ms)
            .saturating_sub(self.started_at_ms)
    }

    pub fn is_failed_unacked(&self) -> bool {
        matches!(self.status, TaskStatus::Failed) && !self.acked
    }

    /// Whether the task card is within the caps of the session DTOs.
    pub fn validate(&self) -> Result<(), LimitError> {
        check_chars("task id", self.id.as_str(), ID_MAX_CHARS)?;
        check_chars("task session", self.session.as_str(), ID_MAX_CHARS)?;
        check_chars("task owner", self.owner.as_str(), ID_MAX_CHARS)?;
        check_chars("task label", &self.label, NAME_MAX_CHARS)?;
        check_chars("task command", &self.command, TEXT_MAX_CHARS)?;
        check_bytes("task cwd", &self.cwd.to_string_lossy(), PATH_MAX_BYTES)?;
        check_bytes(
            "task output path",
            &self.output_path.to_string_lossy(),
            PATH_MAX_BYTES,
        )?;
        if let Some(progress) = &self.progress {
            progress.validate()?;
        }
        Ok(())
    }
}

/// Derive the rail label from a command: first two words, `cargo build --release` → `cargo build`.
pub fn task_label_from_command(command: &str) -> String {
    let mut words = command
        .split_whitespace()
        .filter(|w| !w.contains('='))
        .take(2)
        .collect::<Vec<_>>();
    if words.len() == 2 && words[1].starts_with('-') {
        words.truncate(1);
    }
    if words.is_empty() {
        return "task".to_string();
    }
    let label = words.join(" ");
    if label.chars().count() > 32 {
        format!("{}…", truncate_chars(&label, 31))
    } else {
        label
    }
}
