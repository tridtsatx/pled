use serde::de::DeserializeOwned;
use serde_json::Value;
use std::borrow::Cow;
use std::path::{Path, PathBuf};

use crate::hashline::{self, Applied, Op};
use crate::{ACCEPT_LARGE_OUTPUT_KEY, INTENT_KEY, ToolError};

/// Strip `intent` (and the retired `accept_large_output`, which older models still
/// send and no tool honours) and deserialise tool arguments into `T`.
pub fn parse_input<T: DeserializeOwned>(mut input: Value) -> Result<T, ToolError> {
    if let Value::Object(ref mut map) = input {
        map.remove(INTENT_KEY);
        map.remove(ACCEPT_LARGE_OUTPUT_KEY);
    }
    serde_json::from_value(input).map_err(|e| ToolError::InvalidInput(e.to_string()))
}

/// The transcript-cell body: real output, head+tail-capped at
/// `PREVIEW_CAP_CHARS` — enough for the cell's collapsed view and for
/// `ctrl+o` expansion, bounded so the transcript stays light.
pub fn preview_body(text: &str) -> String {
    pled_harness_types::truncate_head_tail(text, pled_harness_types::PREVIEW_CAP_CHARS)
}

/// The new text of a whole-file change with its unified diff (context 3)
/// and line counts.
pub(crate) struct FileChange {
    pub new: String,
    pub diff: String,
    pub stat: pled_harness_types::DiffStat,
}

/// Diff `old` → `new` on the blocking pool. A large rewrite is real CPU work
/// (bounded by `pled_harness_render::DIFF_TIMEOUT`, plus tokenising up to the
/// whole-file limit) that must not stall a runtime worker the daemon's event
/// loop shares; the new text moves in and comes back so nothing is copied.
pub(crate) async fn diff_off_runtime(
    old: String,
    new: String,
    rel_path: String,
) -> Result<FileChange, ToolError> {
    tokio::task::spawn_blocking(move || {
        let (diff, stat) = pled_harness_render::unified_diff(&old, &new, &rel_path, 3);
        FileChange { new, diff, stat }
    })
    .await
    .map_err(|err| ToolError::failed(format!("diff task failed: {err}")))
}

/// Check if a path is outside the workspace directory `cwd`. Windows: compared
/// with the same folding the filesystem does (case, separators).
pub fn is_outside_workspace(path: &Path, cwd: &Path) -> bool {
    let canonical_cwd = match cwd.canonicalize() {
        Ok(c) => strip_verbatim_prefix(c),
        Err(_) => cwd.to_path_buf(),
    };
    let canonical_path = canonicalize_best_effort(path);
    !pled_harness_types::path_key_of(&canonical_path, cfg!(windows)).starts_with(
        pled_harness_types::path_key_of(&canonical_cwd, cfg!(windows)),
    )
}

/// Canonical path when it exists; otherwise canonicalizes the deepest existing
/// ancestor and re-appends the missing tail.
pub fn canonicalize_best_effort(path: &Path) -> PathBuf {
    if let Ok(c) = path.canonicalize() {
        return strip_verbatim_prefix(c);
    }
    let mut stack = Vec::new();
    let mut curr = path;
    while !curr.exists() {
        if let Some(parent) = curr.parent() {
            if let Some(name) = curr.file_name() {
                stack.push(name);
            }
            curr = parent;
        } else {
            break;
        }
    }
    let mut base = curr.canonicalize().unwrap_or_else(|_| curr.to_path_buf());
    while let Some(segment) = stack.pop() {
        base.push(segment);
    }
    strip_verbatim_prefix(base)
}

/// [`pled_harness_types::strip_verbatim`] on Windows; other systems get the path back
/// unchanged.
pub fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(pled_harness_types::strip_verbatim(
            path.to_string_lossy().into_owned(),
        ))
    } else {
        path
    }
}

/// Path shown to the user and model (Windows: backslashes), relative to `cwd` when inside it.
pub fn display_path(path: &Path) -> String {
    let shown = path.to_string_lossy();
    if cfg!(windows) {
        shown.replace('/', "\\")
    } else {
        shown.into_owned()
    }
}

/// The shell a hook or monitor command runs as `<shell> /c <command>` (`-c` on
/// Unix): `sh` on Unix; on Windows `%COMSPEC%` (`cmd.exe`) when set, else `cmd.exe`.
pub fn command_shell() -> PathBuf {
    #[cfg(not(windows))]
    {
        PathBuf::from("sh")
    }
    #[cfg(windows)]
    {
        std::env::var_os("COMSPEC")
            .filter(|shell| !shell.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("cmd.exe"))
    }
}

/// The flag that makes [`command_shell`] run a command string: `-c` for a POSIX
/// shell, `/c` for `cmd.exe`.
pub fn command_shell_flag() -> &'static str {
    if cfg!(windows) { "/c" } else { "-c" }
}

/// A command that runs `command` in the shell hooks and monitors use: `sh -c` on Unix;
/// on Windows `cmd.exe /s /c "<command>"`, the text passed as written. `Command::arg`
/// would escape its quotes with backslashes, which `cmd.exe` does not read, so a command
/// with a quoted argument (`echo "a b"`) would run mangled; `/s` strips exactly the
/// outer pair of quotes added here and nothing inside.
pub fn shell_command(command: &str) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(command_shell());
    #[cfg(windows)]
    cmd.raw_arg(format!("/s {} \"{command}\"", command_shell_flag()));
    #[cfg(not(windows))]
    cmd.arg(command_shell_flag()).arg(command);
    cmd
}

/// `content` with its line endings made to match `previous` (the file it
/// replaces): a CRLF file stays CRLF and an LF file stays LF. Mixed endings are
/// kept as written. A file that did not exist is LF.
pub fn preserve_line_endings(content: String, previous: Option<&str>) -> String {
    let Some(previous) = previous else {
        return content;
    };
    let crlf = crate::builtin::edit_replace::dominant_crlf(previous);
    if !crlf || !content.contains('\n') {
        return content;
    }
    let lf: Cow<'_, str> = if content.contains('\r') {
        Cow::Owned(content.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(&content)
    };
    lf.replace('\n', "\r\n")
}

/// Cap on lines of fresh anchored context appended to a successful hashline edit.
const REPORT_CONTEXT_LINES: usize = 16;
/// Lines of context kept around each changed range in that report.
const REPORT_RADIUS: usize = 1;

/// Path shown to the user and model: relative to `cwd` when inside it.
pub fn rel_path(full: &Path, cwd: &Path) -> String {
    let rel = full.strip_prefix(cwd).unwrap_or(full);
    if cfg!(windows) {
        display_path(rel)
    } else {
        rel.to_string_lossy().to_string()
    }
}

/// Read a text file for editing: refuses non-regular, too-large (over
/// [`crate::registry::MAX_SOURCE_FILE_BYTES`]), binary (NUL in the first 8 KiB) and
/// non-UTF-8 files. `shown` is the path as the model wrote it.
pub async fn read_text_file(full: &Path, shown: &str) -> Result<String, ToolError> {
    crate::registry::read_source_file(full, crate::registry::MAX_SOURCE_FILE_BYTES)
        .await
        .map_err(|err| match err {
            crate::registry::SourceReadError::Io(io) => ToolError::Io(io),
            other => ToolError::failed(other.message("edit", shown)),
        })
}

/// Before a credential or secret file's text can reach the model, ask the
/// question `read` asks (Exec/Confirm semantics: Build and Auto ask, Plan
/// denies). The draft is `read`'s own, so one session grant covers both tools.
/// `edit`, `multi_edit` and `write` ask before loading such a file: their
/// refusals (stale anchors, ledger conflicts, the closest region of a missed
/// `old_string`) and reports quote its current lines. `shown` is the path as
/// the model wrote it; the resolved path counts too, so a symlink
/// `notes.txt -> .env` is the secret it points at.
pub(crate) async fn ask_secret_read(
    ctx: &crate::ToolCtx,
    shown: &str,
    full: &Path,
) -> Result<(), ToolError> {
    ask_secret_read_as(ctx, shown, full, false).await
}

/// [`ask_secret_read`] for the read-only tools (`read`, `grep`): a file the user attached to
/// the conversation was handed over on purpose, so the host may let the read through without
/// asking. Only that exact file counts (never a folder it lies in), and never one of Pled's
/// own credential files or a `/proc` path ([`pled_harness_risk::is_never_attachable`]). The
/// host still runs its deny rules and Plan mode first: an attachment turns an ask into an
/// allow and nothing else. The writers keep [`ask_secret_read`]: attaching a file says
/// nothing about changing it.
pub(crate) async fn ask_secret_read_unless_attached(
    ctx: &crate::ToolCtx,
    shown: &str,
    full: &Path,
) -> Result<(), ToolError> {
    let attached = ctx.host.path_attached(full) && {
        let given = full.to_string_lossy();
        let canonical = canonicalize_best_effort(full)
            .to_string_lossy()
            .into_owned();
        ![shown, given.as_ref(), canonical.as_str()]
            .into_iter()
            .any(pled_harness_risk::is_never_attachable)
    };
    ask_secret_read_as(ctx, shown, full, attached).await
}

async fn ask_secret_read_as(
    ctx: &crate::ToolCtx,
    shown: &str,
    full: &Path,
    attached: bool,
) -> Result<(), ToolError> {
    let secret = pled_harness_risk::is_protected_read(shown)
        || pled_harness_risk::is_protected_read(&full.to_string_lossy())
        || pled_harness_risk::is_protected_read(&canonicalize_best_effort(full).to_string_lossy());
    if !secret {
        return Ok(());
    }
    let mut draft = crate::host::PermissionDraft::new(
        ctx.agent.clone(),
        ctx.agent_name.clone(),
        ctx.call_id.clone(),
        format!("Read secret file: {shown}"),
        format!(
            "{shown} is a credential or secret file; reading it pulls it into the model's context."
        ),
        Some(pled_harness_risk::RiskLevel::Confirm),
    )
    .with_tool(super::read::NAME, crate::ToolKind::Exec);
    if attached {
        draft = draft.with_user_attached();
    }
    ctx.host
        .request_permission(draft)
        .await
        .into_result("user denied reading the secret file")
        .map(|_| ())
}

/// The error for a `read` of a path in the host's upload store that is gone: uploads are
/// dropped oldest first to stay within the store's cap, so the file existed once (the
/// message that attached it is still in history). `None` for any other path or a file that
/// is there.
pub(crate) async fn upload_gone(
    ctx: &crate::ToolCtx,
    full: &Path,
    shown: &str,
) -> Option<ToolError> {
    let root = ctx.host.upload_root()?;
    if !full.starts_with(&root) {
        return None;
    }
    match tokio::fs::metadata(full).await {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Some(ToolError::failed(format!(
                "{shown} is no longer stored on this host: uploaded files are dropped, oldest \
                 first, to stay within the upload limit. Ask the user to attach it again."
            )))
        }
        _ => None,
    }
}

/// Files named in a multi-file subject before the rest is summed up.
const SUBJECT_FILES: usize = 8;

/// `3 files (a, b, c)`: the subject of a multi-file permission and cell title.
/// Past [`SUBJECT_FILES`] the first few, a count of the rest and a digest of
/// the whole list: a session grant is keyed on the title, so it must name the
/// exact set — two different 50-file edits never share one.
pub(crate) fn files_subject(names: &[&str]) -> String {
    if names.len() <= SUBJECT_FILES {
        return format!("{} files ({})", names.len(), names.join(", "));
    }
    // ponytail: SipHash with fixed keys — stable within a build, which is all an
    // in-memory session grant needs; a collision would need a crafted path set.
    let mut hasher = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(names, &mut hasher);
    let digest = std::hash::Hasher::finish(&hasher);
    format!(
        "{} files ({}, +{} more; set {digest:016x})",
        names.len(),
        names[..SUBJECT_FILES].join(", "),
        names.len() - SUBJECT_FILES
    )
}

/// Permission title `<verb> <path>` with the standard outside-workspace suffix.
pub fn permission_title(verb: &str, rel: &str, outside: bool) -> String {
    if outside {
        format!("{verb} {rel} (outside workspace)")
    } else {
        format!("{verb} {rel}")
    }
}

/// Atomic write ([`crate::registry::write_atomic`]: hidden temp file beside the
/// destination, original mode carried over, then rename). Writes through a symlink to
/// its target instead of replacing the link, and invalidates the walk cache.
pub async fn write_atomic(full: &Path, content: &str) -> Result<(), ToolError> {
    let dest = tokio::fs::canonicalize(full)
        .await
        .unwrap_or_else(|_| full.to_path_buf());
    crate::registry::write_atomic(&dest, content.as_bytes()).await?;
    crate::walk::invalidate_path(&dest);
    Ok(())
}

/// Model-visible summary of one applied hashline edit: counts, relocation notes, and the
/// fresh anchored lines around every change (so the next edit needs no re-read).
pub fn hashline_report(rel: &str, applied: &Applied) -> String {
    let mut out = format!(
        "Edited {rel}: {} op(s) applied (+{} -{} lines).",
        applied.changed.len(),
        applied.added,
        applied.removed
    );
    for r in &applied.relocations {
        out.push_str(&format!(
            "\nNote: op {} {} anchor line {} had moved; matched by hash at line {}.",
            r.op, r.role, r.from, r.to
        ));
    }
    out.push_str("\nUpdated:\n");
    out.push_str(&hashline::snippet(
        &applied.content,
        &applied.changed,
        REPORT_RADIUS,
        REPORT_CONTEXT_LINES,
        false,
    ));
    out
}

/// Reject NUL bytes in any replacement text.
pub fn reject_nul_in_ops(ops: &[Op]) -> Result<(), ToolError> {
    let has_nul = |lines: &[String]| lines.iter().any(|l| l.contains('\0'));
    for (i, op) in ops.iter().enumerate() {
        let bad = match op {
            Op::Replace { lines, .. }
            | Op::InsertAfter { lines, .. }
            | Op::InsertBefore { lines, .. } => has_nul(lines),
            Op::Delete { .. } => false,
        };
        if bad {
            return Err(ToolError::invalid(format!(
                "op {} text cannot contain NUL byte",
                i + 1
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "helpers_tests.rs"]
mod helper_tests;
