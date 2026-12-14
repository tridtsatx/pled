//! Collapsible tool-call rows, exploration groups, and structured command renderers.

pub mod ansi;
pub mod bash_view;
pub(crate) mod document;
pub mod group_row;
pub mod model;
mod model_transcript;
pub mod parsers;
pub mod renderers;
pub mod tool_row;
mod tool_row_background;
mod tool_row_body;
mod tool_row_extras;
mod tool_row_kinds;
mod tool_row_preview;

pub use ansi::{CappedOutput, MAX_EXPANDED_BYTES, MAX_EXPANDED_LINES, cap_output, strip_ansi};
pub use group_row::{GroupRow, MAX_GROUP_DISPLAY_ITEMS};
pub use model::{
    BackgroundTaskMeta, GroupedTranscriptEntry, ToolCallRow, ToolGroup, ToolKind, ToolPatch,
    ToolRowStatus, format_duration_ms, group_consecutive_calls, is_groupable_tool, short_cwd,
};
pub use parsers::{
    CommandKind, CommandOutput, DiagnosticItem, DiagnosticLevel, DiagnosticSnippet,
    DiagnosticsView, GitCommitItem, GitDiffFile, GitDiffView, GitLogView, GitPathStatus,
    GitStatusEntry, GitStatusView, SnippetLine, SnippetMark, TestCaseItem, TestCaseStatus,
    TestFailure, TestGroup, TestRunView, detect_command, parse_command_output,
};
pub use renderers::render_command_output;
pub use tool_row::ToolRow;
pub use tool_row_extras::{ImageHandler, ToolExtras};

#[cfg(test)]
#[path = "tools_tests.rs"]
mod tools_tests;
