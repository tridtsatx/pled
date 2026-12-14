//! Durable per-tool-call inspection for `Request::GetToolCall`.
//!
//! One atomic record per (session, agent, call): the actual arguments the call
//! ran with, the actual (redacted) result, the image refs it produced and the
//! immutable file before/after snapshots its write lock protected. Records live
//! in the session's store (`tool_inspections`, session-scoped with cascade +
//! `clear_context` purge), so they survive reconnect and daemon restart; nothing
//! here runs while idle and there is no second runtime.
//!
//! What is stored, and what is deliberately not:
//! - arguments/result are bounded with explicit `*_truncated` flags; the result
//!   is the redacted text the engine already shows, never the preview passed
//!   off as full output;
//! - file snapshots are the texts the tools read/wrote under their per-file
//!   write locks (no read-before/read-after race, no whole-tree scan, no
//!   guessing filenames from args). Only files the call actually changed are
//!   listed — command side effects never become a fake whole-tree diff;
//! - secret files keep hashes/sizes only, never raw text; binary sides keep
//!   metadata only; oversized sides keep an explicit head+tail slice;
//! - images are stored as refs (hash + mime), never payload bytes.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use pled_harness_types::{AgentId, CallId, ImageRef, TaskId, ToolCallDetails, ToolFilePatch};
use serde_json::Value;

use crate::session::Session;

/// Arguments JSON kept whole up to here; past it the record keeps an explicit
/// preview object and sets `arguments_truncated`.
pub(crate) const ARGS_JSON_CAP_BYTES: usize = 64 * 1024;
/// Full redacted result text kept up to here (head+tail) with `result_truncated`.
pub(crate) const RESULT_CAP_BYTES: usize = 512 * 1024;
/// One side of one file snapshot kept up to here (head+tail) with per-patch
/// `truncated`.
pub(crate) const PATCH_SIDE_CAP_BYTES: usize = 64 * 1024;
/// Files of one call whose texts are kept; the rest keep hashes/sizes only
/// (still enough to compare `after_hash` against current disk) with
/// `truncated` set.
pub(crate) const PATCH_MAX_TEXT_FILES: usize = 32;

/// Full detail for one tool call of this session. `Err` names the problem:
/// an agent outside this session, or a call with no record.
pub(crate) async fn get_tool_call_details(
    session: &Arc<Session>,
    agent: &AgentId,
    call_id: &CallId,
) -> Result<ToolCallDetails, String> {
    if session.agent(agent).is_none() {
        return Err(format!("agent not found: {agent}"));
    }
    let record = session
        .store
        .load_tool_inspection(&session.id, agent, call_id)
        .await
        .map_err(|e| e.to_string())?;
    let Some(record) = record else {
        return Err(format!("unknown tool call: {call_id}"));
    };
    let arguments: Value = serde_json::from_str(&record.arguments_json)
        .map_err(|e| format!("stored tool record is corrupt (arguments): {e}"))?;
    let images: Vec<ImageRef> = serde_json::from_str(&record.images_json)
        .map_err(|e| format!("stored tool record is corrupt (images): {e}"))?;
    let patches: Vec<ToolFilePatch> = serde_json::from_str(&record.patches_json)
        .map_err(|e| format!("stored tool record is corrupt (patches): {e}"))?;
    Ok(ToolCallDetails {
        agent: record.agent,
        call_id: record.call_id,
        name: record.name,
        arguments,
        arguments_truncated: record.arguments_truncated,
        result: record.result,
        is_error: record.is_error,
        result_truncated: record.result_truncated,
        images,
        patches,
        truncated: record.truncated,
    })
}

/// Persist one call's record. Store errors are returned (a failed save must
/// be visible, never a silent `unknown tool call` on the next fetch). The
/// tool result itself still stands — the caller decides how to surface it.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn record_tool_call(
    session: &Arc<Session>,
    agent: &AgentId,
    call_id: &CallId,
    name: &str,
    arguments: &Value,
    result: Option<&str>,
    is_error: bool,
    images: &[ImageRef],
    files: &[pled_harness_tools::ToolFileSnapshot],
    output_task: Option<&TaskId>,
) -> Result<(), String> {
    let (arguments, arguments_truncated) = truncate_args(arguments);
    let (result, result_truncated) = match result {
        Some(text) => {
            let (capped, truncated) = cap_text(text, RESULT_CAP_BYTES);
            (Some(capped), truncated)
        }
        None => (None, false),
    };
    let cwd = session.meta().cwd;
    let (patches, patches_truncated) = build_patches(&cwd, files);
    let truncated = arguments_truncated || result_truncated || patches_truncated;
    let record = pled_harness_store::ToolInspectionRecord {
        session: session.id.clone(),
        agent: agent.clone(),
        call_id: call_id.clone(),
        name: name.to_string(),
        arguments_json: serde_json::to_string(&arguments).unwrap_or_else(|_| "null".to_string()),
        result,
        is_error,
        arguments_truncated,
        result_truncated,
        images_json: serde_json::to_string(images).unwrap_or_else(|_| "[]".to_string()),
        patches_json: serde_json::to_string(&patches).unwrap_or_else(|_| "[]".to_string()),
        truncated,
        output_task: output_task.cloned(),
        created_at_ms: pled_harness_types::now_ms(),
    };
    if let Err(error) = session.store.save_tool_inspection(&record).await {
        return Err(format!(
            "tool inspection: cannot persist {}/{}/{}: {error}",
            session.id, agent, call_id,
        ));
    }
    Ok(())
}

/// Record for a call whose cell ends without the call having run here (a loop
/// transport's CLI refused it, the stream broke mid-arguments, the turn ended
/// before dispatch), so opening the cell finds a row instead of `unknown tool
/// call`. A row already there is kept: the call may have run and recorded its
/// real result before its result message was lost.
pub(crate) async fn record_unrun_call(
    session: &Arc<Session>,
    agent: &AgentId,
    call_id: &CallId,
    name: &str,
    arguments: &Value,
    result: &str,
) {
    if let Ok(Some(_)) = session
        .store
        .load_tool_inspection(&session.id, agent, call_id)
        .await
    {
        return;
    }
    if let Err(error) = record_tool_call(
        session,
        agent,
        call_id,
        name,
        arguments,
        Some(result),
        true,
        &[],
        &[],
        None,
    )
    .await
    {
        log::warn!("{error}");
    }
}

/// Arguments whole when they fit; otherwise an explicit preview object.
/// Always valid JSON, always flagged.
fn truncate_args(value: &Value) -> (Value, bool) {
    let raw = serde_json::to_string(value).unwrap_or_else(|_| "null".to_string());
    if raw.len() <= ARGS_JSON_CAP_BYTES {
        return (value.clone(), false);
    }
    let preview = pled_harness_types::truncate_head_tail(&raw, 8_000);
    (
        serde_json::json!({
            "_truncated": true,
            "original_bytes": raw.len(),
            "preview": preview,
        }),
        true,
    )
}

/// Head+tail slice with the engine's own marker when over `cap`.
fn cap_text(text: &str, cap: usize) -> (String, bool) {
    if text.len() <= cap {
        return (text.to_string(), false);
    }
    (
        pled_harness_tools::registry::cap_output_bytes(text, cap).into_owned(),
        true,
    )
}

/// Snapshots the tools captured under their write locks, turned into review
/// records. Hash contract (frozen with the UI; the UI computes the same):
/// `before_hash`/`after_hash` are lowercase-hex SHA-256
/// (`pled_harness_image::store::hash_hex`) of the exact bytes read/written — no
/// newline or UTF-8 normalization. A side whose file is absent (created or
/// deleted) is `text None + bytes None + hash ""` and is complete, not
/// truncated. A side whose text is withheld (secret, binary, over budget) is
/// `text None + bytes Some(len) + hash <real sha256>` with patch
/// `truncated: true` (`binary: true` refines binary content); an oversized
/// kept side is a head+tail slice whose hash is still of the full text.
/// So: absent file = bytes None + hash ""; withheld = bytes Some + hash set.
fn build_patches(
    cwd: &Path,
    files: &[pled_harness_tools::ToolFileSnapshot],
) -> (Vec<ToolFilePatch>, bool) {
    let mut out = Vec::with_capacity(files.len().min(PATCH_MAX_TEXT_FILES));
    let mut truncated_any = false;
    for (index, file) in files.iter().enumerate() {
        let path = rel_path(cwd, &file.path);
        let secret = is_secret(&path, &file.canonical);
        let binary = file
            .before
            .as_deref()
            .is_some_and(|text| text.contains('\0'))
            || file
                .after
                .as_deref()
                .is_some_and(|text| text.contains('\0'));
        let before_bytes = file.before.as_ref().map(|text| text.len() as u64);
        let after_bytes = file.after.as_ref().map(|text| text.len() as u64);
        let before_hash = file
            .before
            .as_deref()
            .map(|text| pled_harness_image::store::hash_hex(text.as_bytes()))
            .unwrap_or_default();
        let after_hash = file
            .after
            .as_deref()
            .map(|text| pled_harness_image::store::hash_hex(text.as_bytes()))
            .unwrap_or_default();
        // Withheld sides (secret/binary/budget) are metadata only; missing
        // sides (created/deleted) are complete as they are.
        let over_budget =
            index >= PATCH_MAX_TEXT_FILES && (file.before.is_some() || file.after.is_some());
        if secret || binary || over_budget {
            truncated_any = true;
            out.push(ToolFilePatch {
                path,
                before: None,
                after: None,
                before_hash,
                after_hash,
                truncated: true,
                binary,
                before_bytes,
                after_bytes,
            });
            continue;
        }
        let (before, before_cut) = match file.before.as_deref() {
            Some(text) => {
                let (capped, cut) = cap_text(text, PATCH_SIDE_CAP_BYTES);
                (Some(capped), cut)
            }
            None => (None, false),
        };
        let (after, after_cut) = match file.after.as_deref() {
            Some(text) => {
                let (capped, cut) = cap_text(text, PATCH_SIDE_CAP_BYTES);
                (Some(capped), cut)
            }
            None => (None, false),
        };
        truncated_any |= before_cut || after_cut;
        out.push(ToolFilePatch {
            path,
            before,
            after,
            before_hash,
            after_hash,
            truncated: before_cut || after_cut,
            binary: false,
            before_bytes,
            after_bytes,
        });
    }
    (out, truncated_any)
}

/// Relative to `cwd` when inside it, absolute otherwise.
fn rel_path(cwd: &Path, full: &Path) -> PathBuf {
    full.strip_prefix(cwd)
        .map(Path::to_path_buf)
        .unwrap_or_else(|_| full.to_path_buf())
}

/// Credential/secret files never persist raw text (hashes and sizes only).
/// Classification uses the canonical target frozen under the call's write
/// lock (plus the unresolved path as defense in depth), so a symlink such as
/// `notes.txt -> .env` is treated as the secret it points at.
fn is_secret(path: &Path, canonical: &Path) -> bool {
    pled_harness_risk::is_protected_read(&canonical.to_string_lossy())
        || pled_harness_risk::is_protected_read(&path.to_string_lossy())
}

#[cfg(test)]
#[path = "tool_inspection_tests.rs"]
pub(crate) mod tool_inspection_tests;
