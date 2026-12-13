//! ACP tool-call content and follow-along locations built from a Pled Harness tool
//! row (name, title, preview) or a permission request (tool, title, detail).
//!
//! An edit whose preview is a complete unified diff becomes one ACP `Diff` per
//! hunk; anything else keeps the preview as text. Locations come, in order,
//! from the diff headers, from the call's JSON arguments (the preview while a
//! call is starting), or from the `<Verb> <path>` title of a file tool. ACP
//! wants absolute paths, so a relative one is joined to the session cwd and
//! dropped when that is unknown.

use std::path::{Path, PathBuf};

use agent_client_protocol::v1::schema::{
    Content, ContentBlock, Diff, TextContent, ToolCall as AcpToolCall, ToolCallContent, ToolCallId,
    ToolCallLocation, ToolCallUpdateFields, ToolKind,
};
use pled_harness_types::paths;
use pled_harness_types::transcript::ToolStatus;

use crate::mapping::{tool_kind_from_name, tool_status_to_acp};
use crate::unified_diff;

#[cfg(test)]
#[path = "tool_call_tests.rs"]
mod tool_call_tests;

/// Content and locations for one tool row.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct ToolParts {
    pub content: Vec<ToolCallContent>,
    pub locations: Vec<ToolCallLocation>,
}

/// What a tool row shows: `preview` is the transcript preview of a call or the
/// detail of a permission request.
pub(crate) struct ToolRow<'a> {
    pub name: &'a str,
    pub title: &'a str,
    pub preview: &'a str,
}

impl ToolRow<'_> {
    pub(crate) fn parts(&self, cwd: &Path) -> ToolParts {
        let kind = tool_kind_from_name(self.name);
        if kind == ToolKind::Edit
            && let Some(parts) = diff_parts(self.preview, cwd)
        {
            return parts;
        }
        let content = if self.preview.is_empty() {
            Vec::new()
        } else {
            vec![ToolCallContent::Content(Content::new(ContentBlock::Text(
                TextContent::new(self.preview.to_owned()),
            )))]
        };
        let locations = if matches!(kind, ToolKind::Read | ToolKind::Edit) {
            let found = args_locations(self.preview)
                .or_else(|| {
                    title_path(self.name, self.title).map(|path| vec![(path.to_owned(), None)])
                })
                .unwrap_or_default();
            dedup_locations(found.into_iter().filter_map(|(path, line)| {
                absolute(cwd, &path).map(|path| ToolCallLocation::new(path).line(line))
            }))
        } else {
            Vec::new()
        };
        ToolParts { content, locations }
    }

    /// A full `session/update` tool call.
    pub(crate) fn tool_call(&self, call_id: &str, status: ToolStatus, cwd: &Path) -> AcpToolCall {
        let ToolParts { content, locations } = self.parts(cwd);
        let call = AcpToolCall::new(ToolCallId::new(call_id), self.title)
            .kind(tool_kind_from_name(self.name))
            .status(tool_status_to_acp(status))
            .content(content);
        if locations.is_empty() {
            call
        } else {
            call.locations(locations)
        }
    }

    /// Update fields: kind, title and content; locations only when known, so
    /// an update whose preview no longer names the file keeps the ones the
    /// client already has.
    pub(crate) fn update_fields(&self, cwd: &Path) -> ToolCallUpdateFields {
        let ToolParts { content, locations } = self.parts(cwd);
        let fields = ToolCallUpdateFields::new()
            .kind(tool_kind_from_name(self.name))
            .title(self.title.to_owned())
            .content(content);
        if locations.is_empty() {
            fields
        } else {
            fields.locations(locations)
        }
    }
}

fn diff_parts(preview: &str, cwd: &Path) -> Option<ToolParts> {
    let hunks = unified_diff::parse(preview)?;
    let mut content = Vec::with_capacity(hunks.len());
    let mut found = Vec::new();
    for hunk in hunks {
        let path = absolute(cwd, &hunk.path)?;
        let leading_context = hunk
            .old_text
            .lines()
            .zip(hunk.new_text.lines())
            .take_while(|(old, new)| old == new)
            .count();
        let first_change = hunk
            .new_start
            .saturating_sub(1)
            .saturating_add(u32::try_from(leading_context).unwrap_or(u32::MAX));
        found.push(ToolCallLocation::new(path.clone()).line(first_change));
        let old_text = (hunk.old_start != 0 || hunk.old_len != 0).then_some(hunk.old_text);
        content.push(ToolCallContent::Diff(
            Diff::new(path, hunk.new_text).old_text(old_text),
        ));
    }
    Some(ToolParts {
        content,
        locations: dedup_locations(found),
    })
}

/// Paths (and a 0-based line) named by a call's JSON arguments: `path` or
/// `file_path`, `offset` for a read, and `files[].path` for a multi-file edit.
fn args_locations(preview: &str) -> Option<Vec<(String, Option<u32>)>> {
    if !preview.trim_start().starts_with('{') {
        return None;
    }
    #[derive(serde::Deserialize)]
    struct FileArg {
        #[serde(default)]
        path: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct Args {
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        file_path: Option<String>,
        #[serde(default)]
        offset: Option<u64>,
        #[serde(default)]
        files: Vec<FileArg>,
    }
    let args: Args = serde_json::from_str(preview).ok()?;
    let line = args
        .offset
        .and_then(|offset| u32::try_from(offset.saturating_sub(1)).ok());
    let found: Vec<_> = args
        .path
        .or(args.file_path)
        .map(|path| (path, line))
        .into_iter()
        .chain(
            args.files
                .into_iter()
                .filter_map(|file| file.path.map(|path| (path, None))),
        )
        .collect();
    (!found.is_empty()).then_some(found)
}

/// The path of a Pled Harness file tool's `<Verb> <path>` title (`Read src/x.rs`,
/// `edit src/x.rs` while starting, `Edit x (outside workspace)` on a prompt).
fn title_path<'a>(name: &str, title: &'a str) -> Option<&'a str> {
    if !matches!(name, "read" | "edit" | "write") {
        return None;
    }
    let (verb, rest) = title.split_once(' ')?;
    if !verb.eq_ignore_ascii_case(name) {
        return None;
    }
    Some(rest.strip_suffix(" (outside workspace)").unwrap_or(rest))
}

fn absolute(cwd: &Path, path: &str) -> Option<PathBuf> {
    let path = path.trim();
    // `~` is expanded by the tool against a home ACP does not know.
    if path.is_empty() || path.starts_with('~') {
        return None;
    }
    // Model-written text: `C:/x`, `/c/x` and `src/x` are paths on Windows that
    // `Path::is_absolute` and `join` would not read as such.
    let windows = cfg!(windows);
    if paths::is_model_absolute(path, windows) || cwd.is_absolute() {
        Some(paths::resolve_model_path(cwd, path, windows))
    } else {
        None
    }
}

/// First location per path, in order.
fn dedup_locations(locations: impl IntoIterator<Item = ToolCallLocation>) -> Vec<ToolCallLocation> {
    let mut out: Vec<ToolCallLocation> = Vec::new();
    for location in locations {
        if !out.iter().any(|seen| seen.path == location.path) {
            out.push(location);
        }
    }
    out
}
