//! Tool results and errors.

use pled_harness_types::{DiffStat, ImageRef, TaskId};
/// What a tool returns. `content` goes to the model; `title`/`preview`/`diff` go to
/// the transcript row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolOutput {
    /// Result before the turn's final model-facing cap.
    pub content: String,
    /// Transcript row title, e.g. `Edit src/tui/sidebar.rs`. Empty = use the default
    /// `<Name> <first arg>` title built by the core.
    pub title: String,
    /// Short output tail for the transcript row (bounded, a few lines).
    pub preview: String,
    pub diff: Option<DiffStat>,
    /// Set when the call handed work to a background task.
    pub task: Option<TaskId>,
    /// The finished task whose spool holds this call's whole output, when `content` is the
    /// capped head and tail of it (a foreground command). A call that went to the background
    /// names its task in `task` instead. The core keeps the id with the call's record, so a
    /// client can page through what `content` cut.
    pub output_task: Option<TaskId>,
    pub is_error: bool,
    /// Images the call produced (already stored in the image store). They follow the
    /// result in history and render below the call row; they are sent to the model
    /// only when it accepts images.
    pub images: Vec<ImageRef>,
    /// File before/after snapshots the call captured under its write locks (at
    /// most one immutable pair per file it actually changed). Empty when the
    /// call changed no files. The core persists these for `GetToolCall`; never
    /// a whole-tree diff.
    pub files: Vec<ToolFileSnapshot>,
    /// Complete source rows in `content`, pending final truncation.
    pub reads: crate::read_delivery::ReadDelivery,
}

/// Immutable before/after contents of one file a tool call actually changed,
/// captured under the call's write locks. `before` is `None` when the file did
/// not exist (created); `after` is `None` when the call deleted it. Text only:
/// binary and oversized sides are withheld by the core as metadata-only.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolFileSnapshot {
    /// Resolved absolute path.
    pub path: std::path::PathBuf,
    /// Canonical target frozen under the call's write lock (follows symlinks
    /// as far as they resolve; best-effort tail for not-yet-existing files).
    /// The core classifies this — not the unresolved `path` — as secret.
    pub canonical: std::path::PathBuf,
    pub before: Option<String>,
    pub after: Option<String>,
}

impl ToolOutput {
    pub fn text(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            ..Self::default()
        }
    }

    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    pub fn with_preview(mut self, preview: impl Into<String>) -> Self {
        self.preview = preview.into();
        self
    }

    pub fn with_diff(mut self, diff: DiffStat) -> Self {
        self.diff = Some(diff);
        self
    }

    pub fn with_images(mut self, images: Vec<ImageRef>) -> Self {
        self.images = images;
        self
    }

    pub fn with_files(mut self, files: Vec<ToolFileSnapshot>) -> Self {
        self.files = files;
        self
    }

    pub fn with_task(mut self, task: TaskId) -> Self {
        self.task = Some(task);
        self
    }

    pub fn error(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: true,
            ..Self::default()
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    /// Bad arguments; the message goes back to the model as an error result.
    #[error("invalid input: {0}")]
    InvalidInput(String),
    /// The user or the mode denied the call.
    #[error("denied: {0}")]
    Denied(String),
    /// Cancelled by interrupt or agent stop.
    #[error("cancelled")]
    Cancelled,
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    /// Anything else; reported to the model as an error result.
    #[error("{0}")]
    Failed(String),
}

impl ToolError {
    pub fn invalid(msg: impl Into<String>) -> Self {
        Self::InvalidInput(msg.into())
    }

    pub fn failed(msg: impl Into<String>) -> Self {
        Self::Failed(msg.into())
    }
}
