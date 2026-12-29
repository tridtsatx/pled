//! `multi_edit`: several edits, all or nothing. Preferred form: hashline `ops` across
//! several files (`files`); fallback: replacements in one file (`path` + `edits`).
//!
//! Hidden from the model ([`super::legacy::HIDDEN`]): registered and callable, but not
//! offered, so it costs no prefix tokens and `edit` is the only edit tool to choose. It stays
//! because `edit` has no multi-file form with all anchors checked first, and sessions that
//! used it may call it again.

use std::path::Path;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};

use super::edit::{self, Freshness};
use super::edit_replace::{FileText, Replace};
use super::helpers::{
    FileChange, ask_secret_read, canonicalize_best_effort, diff_off_runtime, files_subject,
    hashline_report, is_outside_workspace, parse_input, permission_title, preview_body,
    read_text_file, reject_nul_in_ops, rel_path,
};
use super::landing::{self, FileWrite};
use crate::hashline::{Applied, Op, apply_ops};
use crate::{
    PermissionSubject, Tool, ToolCtx, ToolError, ToolFileSnapshot, ToolKind, ToolOutput,
    WriteIntent,
};

pub const NAME: &str = "multi_edit";

/// Files one hashline call may change: every one is held as old and new text
/// until the write lands, and every one is a path the hooks list for guards.
const MAX_FILES: usize = 200;

/// A unit struct (also constructible with `default()`): tests use the plain
/// value, so it carries no `DefinitionCache`; the registry's own definitions
/// cache covers the per-step cost.
#[derive(Default)]
pub struct MultiEditTool;

#[derive(Deserialize, Default)]
#[serde(default)]
struct SingleEdit {
    old_string: String,
    new_string: String,
    replace_all: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FileOps {
    path: String,
    ops: Vec<Op>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct MultiEditInput {
    /// Hashline form: ops per file.
    files: Vec<FileOps>,
    /// Legacy form: one file, exact replacements.
    path: String,
    edits: Vec<SingleEdit>,
}

/// One file's validated change, ready to write.
struct Planned {
    full_path: std::path::PathBuf,
    rel: String,
    outside: bool,
    original: String,
    applied: Applied,
}

#[async_trait]
impl Tool for MultiEditTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        include_str!("../prompts/multi_edit.md").trim()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "files": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": MAX_FILES,
                    "description": "Hashline form (preferred): one entry per file, each path once.",
                    "items": {
                        "type": "object",
                        "required": ["path", "ops"],
                        "properties": {
                            "path": {"type": "string"},
                            "ops": {
                                "type": "array",
                                "minItems": 1,
                                "description": "Same op objects as the `edit` tool: replace {start, end?, lines}, insert_after / insert_before {at, lines}, delete {start, end?}.",
                                "items": {
                                    "type": "object",
                                    "required": ["op"],
                                    "properties": {
                                        "op": {"type": "string", "enum": ["replace", "insert_after", "insert_before", "delete"]},
                                        "start": {"type": "string"},
                                        "end": {"type": "string"},
                                        "at": {"type": "string"},
                                        "lines": {"type": "array", "items": {"type": "string"}}
                                    }
                                }
                            }
                        }
                    }
                },
                "path": {"type": "string", "description": "Fallback form: the single file."},
                "edits": {
                    "description": "Fallback form: replacements, applied in order.",
                    "type": "array",
                    "minItems": 1,
                    "items": {
                        "type": "object",
                        "required": ["old_string", "new_string"],
                        "properties": {
                            "old_string": {"type": "string"},
                            "new_string": {"type": "string"},
                            "replace_all": {"type": "boolean", "default": false}
                        }
                    }
                }
            }
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Edit
    }

    /// Applies `edit::apply_replacement` sequentially in memory under the path's
    /// write lock (each edit as lenient as `edit`'s); one permission request with
    /// the combined diff; the write lands atomically in a task that finishes even
    /// if the call is dropped; output lists replacements per edit.
    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        let args = parse_input::<MultiEditInput>(input)?;
        if !args.files.is_empty() {
            if !args.path.is_empty() || !args.edits.is_empty() {
                return Err(ToolError::invalid(
                    "use either `files` or path/edits, not both",
                ));
            }
            return call_hashline(args.files, ctx).await;
        }
        if args.path.is_empty() {
            return Err(ToolError::invalid("path cannot be empty"));
        }
        if args.edits.is_empty() {
            return Err(ToolError::invalid("edits cannot be empty"));
        }
        for (i, edit) in args.edits.iter().enumerate() {
            if edit.new_string.contains('\0') || edit.old_string.contains('\0') {
                return Err(ToolError::invalid(format!(
                    "edit #{} strings cannot contain NUL byte",
                    i + 1
                )));
            }
        }
        let full_path = ctx.resolve(Path::new(&args.path));
        ask_secret_read(ctx, &args.path, &full_path).await?;
        // Read, ledger check and write all happen under the ledger lock and the
        // path's write lock (always taken in that order).
        let held = landing::lock(ctx, std::slice::from_ref(&full_path)).await?;
        let original = read_text_file(&full_path, &args.path).await?;
        let rel_path = rel_path(&full_path, &ctx.cwd);

        let mut text = FileText::parse(&original);
        let mut fresh = Freshness::new(ctx, &full_path, &original, WriteIntent::Edit);
        let mut lines = vec![format!(
            "Multi-edited {rel_path} ({} edits):",
            args.edits.len()
        )];
        let mut notes = Vec::new();
        for (i, edit) in args.edits.iter().enumerate() {
            let r = Replace {
                old: &edit.old_string,
                new: &edit.new_string,
                replace_all: edit.replace_all,
                occurrence: None,
                regex: false,
            };
            let label = format!("edit #{}: ", i + 1);
            let done = edit::apply_replacement(&mut fresh, &mut text, r, &label, &rel_path)
                .await
                .map_err(ToolError::invalid)?;
            lines.push(format!("  Edit #{}: {}", i + 1, done.summary));
            if let Some(note) = done.note {
                notes.push(format!("{label}{note}"));
            }
        }
        let current = text.render();
        let _borrow = ctx
            .host
            .ledger_acquire_borrow(
                &ctx.agent,
                &full_path,
                crate::host::BorrowMode::Exclusive,
                None,
                None,
                Some(original.as_str()),
                Some(current.as_str()),
            )
            .await?;
        let pass = ctx
            .host
            .ledger_check(
                &ctx.agent,
                &full_path,
                WriteIntent::Edit,
                Some(original.as_str()),
                Some(current.as_str()),
            )
            .await?;

        let FileChange {
            new: current,
            diff,
            stat,
        } = diff_off_runtime(original.clone(), current, rel_path.clone()).await?;

        let outside = is_outside_workspace(&full_path, &ctx.cwd);
        let perm_title = permission_title("Edit", &rel_path, outside);

        let detail = crate::registry::cap_output_bytes(
            diff.as_str(),
            crate::registry::MAX_PERMISSION_DETAIL_BYTES,
        )
        .into_owned();
        ctx.require_permission_on(
            Some(PermissionSubject::Paths(vec![full_path.clone()])),
            perm_title,
            detail,
            None,
        )
        .await?;

        if !notes.is_empty() {
            lines.push(edit::shown_change(&notes, &diff));
        }
        if let Some(note) = pass.note {
            lines.push(String::new());
            lines.push(note);
        }
        let output_text = lines.join("\n");
        // `original` was read under this call's write lock; freeze canonical
        // under the same lock. `current` is the exact text the write lands.
        let snapshot = ToolFileSnapshot {
            path: full_path.clone(),
            canonical: canonicalize_best_effort(&full_path),
            before: Some(original),
            after: Some(current.clone()),
        };
        let write = FileWrite {
            full_path,
            rel: rel_path.clone(),
            original: None,
            new: current,
            create_parent: false,
        };
        landing::land(ctx, NAME, vec![write], held, output_text.clone()).await?;

        Ok(ToolOutput::text(output_text)
            .with_title(format!("Multi-edit {rel_path}"))
            .with_preview(preview_body(&diff))
            .with_diff(stat)
            .with_files(vec![snapshot]))
    }
}

/// Hashline form: validate every file first (collecting all stale anchors), ask once,
/// then write; a failed write restores the files already written.
async fn call_hashline(files: Vec<FileOps>, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
    if files.len() > MAX_FILES {
        return Err(ToolError::invalid(format!(
            "multi_edit changes at most {MAX_FILES} files per call, and this one lists {}; split \
             it into several calls",
            files.len()
        )));
    }
    let mut seen: Vec<std::path::PathBuf> = Vec::with_capacity(files.len());
    for file in &files {
        if file.path.is_empty() {
            return Err(ToolError::invalid("path cannot be empty"));
        }
        if file.ops.is_empty() {
            return Err(ToolError::invalid(format!(
                "{}: ops cannot be empty",
                file.path
            )));
        }
        reject_nul_in_ops(&file.ops)?;
        let full_path = ctx.resolve(Path::new(&file.path));
        if seen.contains(&full_path) {
            return Err(ToolError::invalid(format!(
                "{} listed twice; put all its ops in one entry",
                file.path
            )));
        }
        seen.push(full_path);
    }
    for (file, full_path) in files.iter().zip(seen.iter()) {
        ask_secret_read(ctx, &file.path, full_path).await?;
    }
    // Every file is read, checked and written under the ledger lock and its write
    // lock, all taken together in a fixed order, so two multi-file edits cannot
    // deadlock.
    let held = landing::lock(ctx, &seen).await?;

    let mut planned: Vec<Planned> = Vec::with_capacity(files.len());
    let mut problems: Vec<String> = Vec::new();
    for (file, full_path) in files.iter().zip(seen.iter()) {
        let original = read_text_file(full_path, &file.path).await?;
        match apply_ops(&original, &file.ops) {
            Ok(applied) => planned.push(Planned {
                rel: rel_path(full_path, &ctx.cwd),
                outside: is_outside_workspace(full_path, &ctx.cwd),
                full_path: full_path.clone(),
                original,
                applied,
            }),
            Err(err) => {
                let why = edit::explain_failed_edit(
                    ctx,
                    full_path,
                    &original,
                    WriteIntent::Hashline,
                    err.to_string(),
                )
                .await;
                problems.push(format!("{}: {why}", file.path));
            }
        }
    }
    let mut notes: Vec<String> = Vec::new();
    let mut _borrows = Vec::with_capacity(planned.len());
    if problems.is_empty() {
        for p in &planned {
            match ctx
                .host
                .ledger_acquire_borrow(
                    &ctx.agent,
                    &p.full_path,
                    crate::host::BorrowMode::Exclusive,
                    None,
                    None,
                    Some(p.original.as_str()),
                    Some(p.applied.content.as_str()),
                )
                .await
            {
                Ok(guard) => _borrows.push(guard),
                Err(ToolError::Failed(why)) => {
                    problems.push(format!("{}: {why}", p.rel));
                    continue;
                }
                Err(other) => return Err(other),
            }
            let checked = ctx
                .host
                .ledger_check(
                    &ctx.agent,
                    &p.full_path,
                    WriteIntent::Hashline,
                    Some(p.original.as_str()),
                    Some(p.applied.content.as_str()),
                )
                .await;
            match checked {
                Ok(pass) => notes.extend(pass.note),
                Err(ToolError::Failed(why)) => problems.push(format!("{}: {why}", p.rel)),
                Err(other) => return Err(other),
            }
        }
    }
    if !problems.is_empty() {
        return Err(ToolError::invalid(format!(
            "{}\nNo file was written.",
            problems.join("\n\n")
        )));
    }

    // All files' diffs and stats in one `spawn_blocking`; `planned` moves in and back out.
    let (planned, detail, added, removed) = tokio::task::spawn_blocking(move || {
        let mut detail = String::new();
        let (mut added, mut removed) = (0u32, 0u32);
        for p in &planned {
            let (diff, stat) =
                pled_harness_render::unified_diff(&p.original, &p.applied.content, &p.rel, 3);
            detail.push_str(&diff);
            added = added.saturating_add(stat.added);
            removed = removed.saturating_add(stat.removed);
        }
        (planned, detail, added, removed)
    })
    .await
    .map_err(|e| ToolError::failed(e.to_string()))?;
    let any_outside = planned.iter().any(|p| p.outside);
    let names: Vec<&str> = planned.iter().map(|p| p.rel.as_str()).collect();
    let subject = match names.as_slice() {
        [one] => (*one).to_string(),
        many => files_subject(many),
    };
    ctx.require_permission_on(
        Some(PermissionSubject::Paths(
            planned.iter().map(|p| p.full_path.clone()).collect(),
        )),
        permission_title("Edit", &subject, any_outside),
        crate::registry::cap_output_bytes(
            detail.as_str(),
            crate::registry::MAX_PERMISSION_DETAIL_BYTES,
        )
        .into_owned(),
        None,
    )
    .await?;

    let mut sections = vec![format!("Multi-edited {} file(s):", planned.len())];
    sections.extend(planned.iter().map(|p| hashline_report(&p.rel, &p.applied)));
    sections.extend(notes);
    let text = sections.join("\n\n");
    // Every `original` was read under this call's locks; freeze each canonical
    // under the same joint lock. Every `applied` content is the exact text
    // its write lands.
    let snapshots: Vec<ToolFileSnapshot> = planned
        .iter()
        .map(|p| ToolFileSnapshot {
            path: p.full_path.clone(),
            canonical: canonicalize_best_effort(&p.full_path),
            before: Some(p.original.clone()),
            after: Some(p.applied.content.clone()),
        })
        .collect();
    let writes = planned
        .into_iter()
        .map(|p| FileWrite {
            full_path: p.full_path,
            rel: p.rel,
            original: Some(p.original),
            new: p.applied.content,
            create_parent: false,
        })
        .collect();
    landing::land(ctx, NAME, writes, held, text.clone()).await?;

    Ok(ToolOutput::text(text)
        .with_title(format!("Multi-edit {subject}"))
        .with_preview(preview_body(&detail))
        .with_diff(pled_harness_types::DiffStat { added, removed })
        .with_files(snapshots))
}

#[cfg(test)]
#[path = "multi_edit_tests.rs"]
mod multi_edit_tests;
