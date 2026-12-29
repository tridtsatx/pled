//! View models for tool-call rows and exploration groups.

use pled_harness_i18n::t;
use pled_harness_types::transcript::ToolStatus;
use pled_harness_types::{ImageRef, TaskOutcome, ToolFilePatch};

use crate::app::TaskTailState;

use super::model_transcript::capitalize_tool_name;

/// Formats millisecond durations compactly for 28 px tool headers (`<1ms`, `40ms`, `1.3s`, `1m 12s`).
pub fn format_duration_ms(ms: u64) -> String {
    if ms == 0 {
        t!("transcript-duration-under-ms")
    } else if ms < 1_000 {
        t!("transcript-duration-ms", ms = ms)
    } else if ms < 60_000 {
        let tenths = (ms + 50) / 100;
        let whole = tenths / 10;
        let frac = tenths % 10;
        if frac == 0 {
            t!("transcript-duration-s", secs = whole)
        } else {
            t!("transcript-duration-s-frac", whole = whole, frac = frac)
        }
    } else {
        let total_secs = (ms + 500) / 1_000;
        let mins = total_secs / 60;
        let secs = total_secs % 60;
        t!(
            "transcript-duration-m-s",
            mins = mins,
            secs = format!("{secs:02}")
        )
    }
}

/// Shortens `$HOME/...` paths for compact header display.
pub fn short_cwd(cwd: &str) -> String {
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
        && let Some(rel) = cwd.strip_prefix(&home)
    {
        if rel.is_empty() {
            return "~".to_owned();
        }
        if let Some(sub) = rel.strip_prefix('/') {
            return format!("~/{sub}");
        }
    }
    cwd.to_owned()
}

/// Visual tool category driving header icon selection and expanded body behavior.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ToolKind {
    Search,
    Read,
    List,
    #[default]
    Bash,
    Edit,
    Web,
    Agent,
    Mcp,
    Other,
}

impl ToolKind {
    /// Classifies a Pled Harness tool name (`bash`, `read`, `grep`, `server__tool`, ...) into a [`ToolKind`].
    pub fn from_tool_name(name: &str) -> Self {
        let lower = name.trim().to_ascii_lowercase();
        match lower.as_str() {
            "grep" | "glob" | "search" | "symbols" => Self::Search,
            "read" | "read_file" | "memory_read" | "memory_recall" | "memory_list" => Self::Read,
            "ls" | "list" => Self::List,
            "bash" | "shell" => Self::Bash,
            "edit" | "multi_edit" | "edit_file" | "apply_patch" | "write" | "write_file"
            | "memory_write" | "memory_forget" => Self::Edit,
            "websearch" | "webfetch" | "web" | "web_search" | "web_fetch" | "search_web" => {
                Self::Web
            }
            "agent" | "ask_parent" | "subagent" => Self::Agent,
            "mcp" => Self::Mcp,
            _ if lower.contains("__") => Self::Mcp,
            _ => Self::Other,
        }
    }

    /// Default human-readable row label for a tool name.
    pub fn default_title(name: &str) -> String {
        let lower = name.trim().to_ascii_lowercase();
        match lower.as_str() {
            "bash" | "shell" => "Bash".to_owned(),
            "read" | "read_file" => t!("transcript-tool-title-read"),
            "grep" | "glob" | "search" => t!("transcript-tool-title-search"),
            "symbols" => t!("transcript-tool-title-symbols"),
            "ls" | "list" => t!("transcript-tool-title-list"),
            "write" | "write_file" => t!("transcript-tool-title-create"),
            "edit" | "multi_edit" | "edit_file" | "apply_patch" => t!("transcript-tool-title-edit"),
            "websearch" | "web_search" | "search_web" => t!("transcript-tool-title-web-search"),
            "webfetch" | "web_fetch" => t!("transcript-tool-title-web-fetch"),
            "web" => t!("transcript-tool-title-web"),
            "agent" | "subagent" => t!("transcript-tool-title-subagent"),
            "ask_parent" => t!("transcript-tool-title-ask-parent"),
            "generate_image" => t!("transcript-tool-title-generate-image"),
            "generate_video" => t!("transcript-tool-title-generate-video"),
            "mcp" => "MCP".to_owned(),
            _ if lower.contains("__") => "MCP".to_owned(),
            _ => capitalize_tool_name(name),
        }
    }
}

/// Execution outcome shown on the right edge of a tool row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ToolRowStatus {
    Running,
    #[default]
    Ok,
    Failed,
    Backgrounded,
    Denied,
}

impl From<ToolStatus> for ToolRowStatus {
    fn from(status: ToolStatus) -> Self {
        match status {
            ToolStatus::Running => Self::Running,
            ToolStatus::Ok => Self::Ok,
            ToolStatus::Error => Self::Failed,
            ToolStatus::Backgrounded => Self::Backgrounded,
            ToolStatus::Denied => Self::Denied,
        }
    }
}

/// Optional live status attached to a [`ToolRowStatus::Backgrounded`] call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackgroundTaskMeta {
    pub id: String,
    pub label: Option<String>,
    /// How the task ended; `None` while it runs.
    pub outcome: Option<TaskOutcome>,
    pub progress_percent: Option<u8>,
    pub progress_label: Option<String>,
    /// The task is running right now (a live rail entry says so): only then does the row
    /// spin. A row whose task the rail does not know stays still.
    pub live: bool,
    /// What a finished task printed last (or unavailable); `None` until it has been read.
    pub tail: Option<TaskTailState>,
}

impl BackgroundTaskMeta {
    /// Creates running background task metadata for `id`.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: None,
            outcome: None,
            progress_percent: None,
            progress_label: None,
            live: false,
            tail: None,
        }
    }
}

/// File modification snapshot displayed inside an expanded tool row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolPatch {
    pub path: String,
    pub before: Option<String>,
    pub after: Option<String>,
    pub diff_stats: Option<(u32, u32)>,
    pub truncated: bool,
    pub binary: bool,
}

impl From<&ToolFilePatch> for ToolPatch {
    fn from(patch: &ToolFilePatch) -> Self {
        Self {
            path: patch.path.display().to_string(),
            before: patch.before.clone(),
            after: patch.after.clone(),
            diff_stats: None,
            truncated: patch.truncated,
            binary: patch.binary,
        }
    }
}

/// View model consumed by [`super::ToolRow`] and [`super::GroupRow`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolCallRow {
    pub id: String,
    pub name: String,
    pub kind: ToolKind,
    pub status: ToolRowStatus,
    pub title: String,
    pub summary: String,
    pub meta: Option<String>,
    pub note: Option<String>,
    pub command: Option<String>,
    pub cwd: Option<String>,
    pub exit_code: Option<i32>,
    /// The command's own timeout killed it (it has no exit code then).
    pub timed_out: bool,
    pub duration_ms: Option<u64>,
    pub diff_stats: Option<(u32, u32)>,
    pub output: String,
    pub output_truncated: bool,
    pub patches: Vec<ToolPatch>,
    pub background_task: Option<BackgroundTaskMeta>,
    pub is_new_file: bool,
    /// Images the call returned (rendered PDF pages, figures), at most
    /// [`super::document::MAX_RESULT_IMAGES`]; set once the durable details arrive.
    pub images: Vec<ImageRef>,
    /// Images the call returned beyond `images`.
    pub images_more: usize,
}

impl ToolCallRow {
    /// Creates a row with inferred `kind` and default `title` from `name`.
    pub fn new(id: impl Into<String>, name: impl Into<String>, status: ToolRowStatus) -> Self {
        let name = name.into();
        let kind = ToolKind::from_tool_name(&name);
        let title = ToolKind::default_title(&name);
        let is_new_file = matches!(name.as_str(), "write" | "write_file");
        Self {
            id: id.into(),
            name,
            kind,
            status,
            title,
            summary: String::new(),
            meta: None,
            note: None,
            command: None,
            cwd: None,
            exit_code: None,
            timed_out: false,
            duration_ms: None,
            diff_stats: None,
            output: String::new(),
            output_truncated: false,
            patches: Vec::new(),
            background_task: None,
            is_new_file,
            images: Vec::new(),
            images_more: 0,
        }
    }

    pub fn kind(mut self, kind: ToolKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = summary.into();
        self
    }

    pub fn meta(mut self, meta: impl Into<String>) -> Self {
        self.meta = Some(meta.into());
        self
    }

    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    pub fn command(mut self, command: impl Into<String>) -> Self {
        self.command = Some(command.into());
        self
    }

    pub fn cwd(mut self, cwd: impl Into<String>) -> Self {
        self.cwd = Some(cwd.into());
        self
    }

    pub fn exit_code(mut self, code: i32) -> Self {
        self.exit_code = Some(code);
        self
    }

    pub fn timed_out(mut self, timed_out: bool) -> Self {
        self.timed_out = timed_out;
        self
    }

    pub fn duration_ms(mut self, ms: u64) -> Self {
        self.duration_ms = Some(ms);
        self
    }

    pub fn diff_stats(mut self, added: u32, removed: u32) -> Self {
        self.diff_stats = Some((added, removed));
        self
    }

    pub fn output(mut self, output: impl Into<String>) -> Self {
        self.output = output.into();
        self
    }

    pub fn output_truncated(mut self, truncated: bool) -> Self {
        self.output_truncated = truncated;
        self
    }

    pub fn patches(mut self, patches: Vec<ToolPatch>) -> Self {
        self.patches = patches;
        self
    }

    pub fn background_task(mut self, task: BackgroundTaskMeta) -> Self {
        self.background_task = Some(task);
        self
    }

    pub fn is_new_file(mut self, is_new: bool) -> Self {
        self.is_new_file = is_new;
        self
    }

    /// Spins only while running inside live work (`live`: the owning turn or agent
    /// is still going). A row stuck in `Running` after its turn ended stays still.
    pub fn animates(&self, live: bool) -> bool {
        live && self.status == ToolRowStatus::Running
    }

    /// A live edit or write with no diff yet: its body shows the loading skeleton.
    pub fn awaits_diff(&self, live: bool) -> bool {
        self.animates(live)
            && self.kind == ToolKind::Edit
            && self.patches.is_empty()
            && self.diff_stats.is_none()
    }
}

/// Group of two or more consecutive read/search/list calls rendered as a single [`super::GroupRow`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolGroup {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub items: Vec<ToolCallRow>,
}

impl ToolGroup {
    /// Builds a group from consecutive exploration calls, computing tally summary counts.
    pub fn from_items(items: Vec<ToolCallRow>) -> Self {
        let id = items
            .first()
            .map(|first| format!("group-{}", first.id))
            .unwrap_or_else(|| "group".to_owned());
        let summary = format_group_summary(&items);
        Self {
            id,
            title: t!("transcript-group-title"),
            summary,
            items,
        }
    }

    /// Returns `true` when any member call is still running.
    pub fn is_live(&self) -> bool {
        self.items
            .iter()
            .any(|item| item.status == ToolRowStatus::Running)
    }

    /// Spins only while a member runs inside live work (see [`ToolCallRow::animates`]).
    pub fn animates(&self, live: bool) -> bool {
        live && self.is_live()
    }
}

/// Transcript entry produced by collapsing consecutive exploration calls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupedTranscriptEntry {
    Single(Box<ToolCallRow>),
    Group(ToolGroup),
}

/// Whether `name` is one of the media generation tools (`generate_image`, `generate_video`).
pub fn is_media_tool(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "generate_image" | "generate_video"
    )
}

/// Returns `true` when `row` is eligible to fold into a [`ToolGroup`].
///
/// Failed, denied, and backgrounded calls stay ungrouped so errors remain directly visible.
pub fn is_groupable_tool(row: &ToolCallRow) -> bool {
    matches!(row.kind, ToolKind::Search | ToolKind::Read | ToolKind::List)
        && matches!(row.status, ToolRowStatus::Ok | ToolRowStatus::Running)
}

/// Collapses maximal runs of two or more consecutive search/read/list calls into [`ToolGroup`]s.
pub fn group_consecutive_calls(rows: Vec<ToolCallRow>) -> Vec<GroupedTranscriptEntry> {
    let mut out = Vec::with_capacity(rows.len());
    let mut pending: Vec<ToolCallRow> = Vec::new();

    for row in rows {
        if is_groupable_tool(&row) {
            pending.push(row);
        } else {
            flush_pending(&mut pending, &mut out);
            out.push(GroupedTranscriptEntry::Single(Box::new(row)));
        }
    }
    flush_pending(&mut pending, &mut out);
    out
}

fn flush_pending(pending: &mut Vec<ToolCallRow>, out: &mut Vec<GroupedTranscriptEntry>) {
    if pending.len() >= 2 {
        out.push(GroupedTranscriptEntry::Group(ToolGroup::from_items(
            std::mem::take(pending),
        )));
    } else if let Some(single) = pending.pop() {
        out.push(GroupedTranscriptEntry::Single(Box::new(single)));
    }
}

fn format_group_summary(items: &[ToolCallRow]) -> String {
    let mut searches = 0usize;
    let mut reads = 0usize;
    let mut lists = 0usize;
    for item in items {
        match item.kind {
            ToolKind::Search => searches += 1,
            ToolKind::Read => reads += 1,
            ToolKind::List => lists += 1,
            ToolKind::Bash
            | ToolKind::Edit
            | ToolKind::Web
            | ToolKind::Agent
            | ToolKind::Mcp
            | ToolKind::Other => {}
        }
    }

    let mut parts = Vec::new();
    if searches > 0 {
        parts.push(t!("transcript-group-searches", count = searches));
    }
    if reads > 0 {
        parts.push(t!("transcript-group-reads", count = reads));
    }
    if lists > 0 {
        parts.push(t!("transcript-group-lists", count = lists));
    }
    parts.join(" · ")
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod model_tests;
