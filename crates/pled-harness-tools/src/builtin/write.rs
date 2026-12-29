//! `write`: create or overwrite a file.

use std::path::Path;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};

use super::helpers::{
    FileChange, ask_secret_read, canonicalize_best_effort, diff_off_runtime, is_outside_workspace,
    parse_input, preserve_line_endings, preview_body,
};
use super::landing::{self, FileWrite};
use crate::{
    PermissionSubject, Tool, ToolCtx, ToolError, ToolFileSnapshot, ToolKind, ToolOutput,
    WriteIntent,
};
pub const NAME: &str = "write";

/// A unit struct (also constructible with `default()`): tests use the plain
/// value, so it carries no `DefinitionCache`; the registry's own definitions
/// cache covers the per-step cost.
#[derive(Default)]
pub struct WriteTool;

#[derive(Deserialize, Default)]
#[serde(default)]
struct WriteInput {
    path: String,
    content: String,
}

#[async_trait]
impl Tool for WriteTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        include_str!("../prompts/write.md").trim()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["path", "content"],
            "properties": {
                "path": {"type": "string"},
                "content": {"type": "string"}
            }
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Edit
    }

    /// Permission title `Write <path>` with a unified diff against the current content
    /// (or `new file, N lines`) as detail; the read of the current content and the
    /// write itself run under the path's write lock, and the write lands atomically
    /// (temp file + rename in the same dir) keeping the existing mode, in a task
    /// that finishes even if the call is dropped (`landing`); an existing secret
    /// file is asked about first, as `read` asks; output
    /// `Wrote <bytes> bytes to <path>`; diff stat from the same diff pass.
    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        let args = parse_input::<WriteInput>(input)?;
        if args.path.is_empty() {
            return Err(ToolError::invalid("path cannot be empty"));
        }
        if args.content.contains('\0') {
            return Err(ToolError::invalid("content contains NUL byte"));
        }
        let full_path = ctx.resolve(Path::new(&args.path));
        // Read, ledger check and write all happen under the ledger lock and the
        // path's write lock (always taken in that order).
        let held = landing::lock(ctx, std::slice::from_ref(&full_path)).await?;

        let old_content = match crate::registry::read_source_file(
            &full_path,
            crate::registry::MAX_SOURCE_FILE_BYTES,
        )
        .await
        {
            Ok(content) => Some(content),
            Err(err) if err.is_not_found() => None,
            Err(err) => {
                return Err(ToolError::failed(err.message("overwrite", &args.path)));
            }
        };
        // A ledger refusal over an existing secret quotes its current lines; asked
        // under the lock, so the file's existence is the one this write replaces.
        if old_content.is_some() {
            ask_secret_read(ctx, &args.path, &full_path).await?;
        }
        // An overwrite keeps the file's line endings: a CRLF file stays CRLF.
        let content = preserve_line_endings(args.content, old_content.as_deref());
        let _borrow = ctx
            .host
            .ledger_acquire_borrow(
                &ctx.agent,
                &full_path,
                crate::host::BorrowMode::Exclusive,
                None,
                None,
                old_content.as_deref(),
                Some(content.as_str()),
            )
            .await?;
        let pass = ctx
            .host
            .ledger_check(
                &ctx.agent,
                &full_path,
                WriteIntent::Write,
                old_content.as_deref(),
                Some(content.as_str()),
            )
            .await?;

        let rel_path = full_path
            .strip_prefix(&ctx.cwd)
            .unwrap_or(&full_path)
            .to_string_lossy()
            .to_string();

        let is_new_file = old_content.is_none();
        // A new file diffs against "": the all-added diff doubles as the cell
        // body (the written content itself) and shows the reviewer what lands
        // on disk. The diff takes owned inputs, so `before` is cloned once
        // for it; the snapshot below reuses the write's own copy.
        let before_for_diff = old_content.clone().unwrap_or_default();
        let FileChange {
            new: content,
            diff,
            stat,
        } = diff_off_runtime(before_for_diff, content, rel_path.clone()).await?;
        let extra_head =
            is_new_file.then(|| format!("new file, {} lines\n", content.lines().count()));

        let outside = is_outside_workspace(&full_path, &ctx.cwd);
        let perm_title = if outside {
            format!("Write {rel_path} (outside workspace)")
        } else {
            format!("Write {rel_path}")
        };

        let capped = crate::registry::cap_output_bytes(
            diff.as_str(),
            crate::registry::MAX_PERMISSION_DETAIL_BYTES,
        );
        let detail = match &extra_head {
            Some(head) => format!("{head}{capped}"),
            None => capped.into_owned(),
        };
        ctx.require_permission_on(
            Some(PermissionSubject::Paths(vec![full_path.clone()])),
            perm_title,
            detail,
            None,
        )
        .await?;

        let mut content_msg = format!("Wrote {} bytes to {rel_path}", content.len());
        if let Some(note) = pass.note {
            content_msg.push_str("\n\n");
            content_msg.push_str(&note);
        }
        let write = FileWrite {
            full_path: full_path.clone(),
            rel: rel_path.clone(),
            original: None,
            new: content,
            create_parent: true,
        };
        // `old_content` was read under this call's write lock; freeze the
        // canonical target under the same lock so a symlink retarget before
        // persist cannot bypass secret classification. The snapshot clones
        // the write struct's copy (one bounded copy, same bytes).
        let snapshot = ToolFileSnapshot {
            path: full_path,
            canonical: canonicalize_best_effort(&write.full_path),
            before: old_content,
            after: Some(write.new.clone()),
        };
        landing::land(ctx, NAME, vec![write], held, content_msg.clone()).await?;

        let preview = preview_body(&diff);
        let title = format!("Write {rel_path}");
        Ok(ToolOutput::text(content_msg)
            .with_title(title)
            .with_preview(preview)
            .with_diff(stat)
            .with_files(vec![snapshot]))
    }
}

#[cfg(test)]
#[path = "write_tests.rs"]
mod write_tests;
