//! Stdio reader/writer tasks and JSON-RPC frame dispatch for [`super::rpc::RpcProcess`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::mpsc;

use crate::antigravity::inbox::TurnInbox;
use crate::antigravity::lock_unpoison;
use crate::antigravity::protocol::{
    JSONRPC_METHOD_NOT_FOUND, PermissionOption, build_permission_response, is_tool_permitted,
};
use crate::antigravity::rpc_types::{
    ActiveTurns, ExitInfo, PendingMap, RpcError, SessionPermissions, StderrTail,
};
use crate::process::ProcessTree;

const MAX_RPC_LINE_BYTES: usize = 8 * 1024 * 1024;
const EXIT_REAP_GRACE: Duration = Duration::from_secs(1);

pub(crate) struct ReaderContext {
    pub(crate) command_label: String,
    pub(crate) pid: Arc<AtomicU32>,
    pub(crate) tree: ProcessTree,
    pub(crate) alive: Arc<AtomicBool>,
    pub(crate) exit_info: Arc<StdMutex<Option<ExitInfo>>>,
    pub(crate) child: Arc<StdMutex<Option<Child>>>,
    pub(crate) stderr_tail: Arc<StdMutex<StderrTail>>,
    pub(crate) outgoing_tx: Arc<StdMutex<Option<mpsc::Sender<String>>>>,
    pub(crate) pending: PendingMap,
    pub(crate) active_turns: Arc<StdMutex<ActiveTurns>>,
    pub(crate) session_permissions: Arc<StdMutex<HashMap<String, SessionPermissions>>>,
}

pub(crate) async fn run_writer(mut stdin: ChildStdin, mut rx: mpsc::Receiver<String>) {
    while let Some(line) = rx.recv().await {
        if stdin.write_all(line.as_bytes()).await.is_err() {
            break;
        }
        if stdin.flush().await.is_err() {
            break;
        }
    }
    let _ = stdin.shutdown().await;
}

pub(crate) async fn run_stderr_reader(mut stderr: ChildStderr, tail: Arc<StdMutex<StderrTail>>) {
    let mut buf = [0u8; 1024];
    loop {
        match stderr.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                lock_unpoison(&tail).push(&buf[..n]);
            }
        }
    }
}

enum LineRead {
    Line,
    Eof,
    TooLong,
}

async fn read_capped_line(
    reader: &mut BufReader<ChildStdout>,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> std::io::Result<LineRead> {
    buf.clear();
    let mut exceeded = false;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return if buf.is_empty() && !exceeded {
                Ok(LineRead::Eof)
            } else if exceeded {
                Ok(LineRead::TooLong)
            } else {
                Ok(LineRead::Line)
            };
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            if !exceeded {
                if buf.len() + pos <= max_bytes {
                    buf.extend_from_slice(&available[..pos]);
                } else {
                    exceeded = true;
                }
            }
            reader.consume(pos + 1);
            return Ok(if exceeded {
                LineRead::TooLong
            } else {
                LineRead::Line
            });
        }
        let len = available.len();
        if !exceeded {
            if buf.len() + len <= max_bytes {
                buf.extend_from_slice(available);
            } else {
                exceeded = true;
            }
        }
        reader.consume(len);
    }
}

pub(crate) async fn run_stdout_reader(stdout: ChildStdout, ctx: ReaderContext) {
    let mut reader = BufReader::new(stdout);
    let mut buf = Vec::with_capacity(4096);

    loop {
        match read_capped_line(&mut reader, &mut buf, MAX_RPC_LINE_BYTES).await {
            Ok(LineRead::Eof) | Err(_) => break,
            Ok(LineRead::TooLong) => {
                log::warn!("antigravity: dropped stdout line exceeding {MAX_RPC_LINE_BYTES} bytes");
                continue;
            }
            Ok(LineRead::Line) => {}
        }

        let trimmed = trim_ascii_whitespace(&buf);
        if trimmed.is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_slice(trimmed) {
            Ok(val) => val,
            Err(err) => {
                log::debug!("antigravity: ignoring non-JSON stdout line: {err}");
                continue;
            }
        };

        handle_incoming(&ctx, msg);
    }

    finalize_process_exit(&ctx).await;
}

fn handle_incoming(ctx: &ReaderContext, msg: Value) {
    let has_method = msg.get("method").and_then(Value::as_str).is_some();
    let has_id = msg.get("id").is_some_and(|v| !v.is_null());

    if has_method && has_id {
        handle_server_request(ctx, &msg);
        return;
    }

    if has_method {
        handle_notification(ctx, &msg);
        return;
    }

    if has_id {
        handle_response(ctx, msg);
    }
}

fn handle_server_request(ctx: &ReaderContext, msg: &Value) {
    let Some(id) = msg.get("id").cloned() else {
        return;
    };
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").unwrap_or(&Value::Null);

    let reply = if method == "session/request_permission" {
        let session_id = params
            .get("sessionId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let tool_name = params
            .get("toolCall")
            .and_then(|tc| tc.get("name"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let options: Vec<PermissionOption> = params
            .get("options")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();

        let allow = {
            let perms = lock_unpoison(&ctx.session_permissions);
            match perms.get(session_id) {
                Some(p) => is_tool_permitted(tool_name, &p.mcp_tools, p.native_web_search),
                None => is_tool_permitted(tool_name, &[], false),
            }
        };
        let result = build_permission_response(&options, allow);
        json!({ "jsonrpc": "2.0", "id": id, "result": result })
    } else {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": JSONRPC_METHOD_NOT_FOUND,
                "message": format!("unsupported client method: {method}"),
            }
        })
    };

    if let Ok(mut line) = serde_json::to_string(&reply) {
        line.push('\n');
        let tx_opt = lock_unpoison(&ctx.outgoing_tx).clone();
        if let Some(tx) = tx_opt
            && let Err(mpsc::error::TrySendError::Full(line)) = tx.try_send(line)
        {
            tokio::spawn(async move {
                let _ = tx.send(line).await;
            });
        }
    }
}

fn handle_notification(ctx: &ReaderContext, msg: &Value) {
    if msg.get("method").and_then(Value::as_str) != Some("session/update") {
        return;
    }
    let Some(params) = msg.get("params") else {
        return;
    };
    let Some(session_id) = params.get("sessionId").and_then(Value::as_str) else {
        return;
    };
    let Some(update) = params.get("update").cloned() else {
        return;
    };

    let target = {
        let turns = lock_unpoison(&ctx.active_turns);
        turns
            .by_session
            .get(session_id)
            .map(|e| (e.prompt_id, Arc::clone(&e.inbox)))
    };
    // Synchronous non-blocking push into TurnInbox: never stalls stdout reader.
    if let Some((prompt_id, inbox)) = target
        && !inbox.push_update(update)
    {
        let mut turns = lock_unpoison(&ctx.active_turns);
        if turns
            .by_session
            .get(session_id)
            .is_some_and(|e| e.prompt_id == prompt_id)
            && let Some(removed) = turns.by_session.remove(session_id)
        {
            for pid in removed.pending_ids {
                turns.prompt_ids.remove(&pid);
            }
        }
    }
}

fn handle_response(ctx: &ReaderContext, msg: Value) {
    let Some(id) = msg.get("id").and_then(Value::as_u64) else {
        return;
    };
    let parsed = if let Some(err) = msg.get("error") {
        let code = err.get("code").and_then(Value::as_i64).unwrap_or(-32000);
        let message = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown JSON-RPC error")
            .to_string();
        Err(RpcError::Remote { code, message })
    } else {
        Ok(msg.get("result").cloned().unwrap_or(Value::Null))
    };

    // Keep the TurnInbox open while any mid-turn steer `session/prompt` ids remain
    // in flight (live-verified on agy 1.5.24: the original prompt returns `end_turn`
    // immediately when a steer takes over, and the steered response arrives later).
    type FinishedTurn = (Arc<TurnInbox>, Result<Value, RpcError>);
    let turn_match: Option<Option<FinishedTurn>> = {
        let mut turns = lock_unpoison(&ctx.active_turns);
        if let Some(sid) = turns.prompt_ids.remove(&id) {
            if let Some(entry) = turns.by_session.get_mut(&sid) {
                entry.pending_ids.remove(&id);
                if parsed.is_err() || entry.last_result.is_none() || has_stop_reason(&parsed) {
                    entry.last_result = Some(merge_turn_results(entry.last_result.take(), parsed));
                }
                if entry.pending_ids.is_empty() {
                    let removed = turns.by_session.remove(&sid);
                    Some(removed.map(|e| {
                        let res = e
                            .last_result
                            .unwrap_or_else(|| Ok(json!({ "stopReason": "end_turn" })));
                        (e.inbox, res)
                    }))
                } else {
                    Some(None)
                }
            } else {
                Some(None)
            }
        } else {
            let waiter = lock_unpoison(&ctx.pending).remove(&id);
            if let Some(tx) = waiter {
                let _ = tx.send(parsed);
            }
            None
        }
    };
    if let Some(Some((inbox, res))) = turn_match {
        inbox.finish(res);
    }
}

fn has_stop_reason(res: &Result<Value, RpcError>) -> bool {
    matches!(res, Ok(v) if v.get("stopReason").and_then(Value::as_str).is_some())
}

fn merge_turn_results(
    prev: Option<Result<Value, RpcError>>,
    next: Result<Value, RpcError>,
) -> Result<Value, RpcError> {
    let Some(prev) = prev else {
        return next;
    };
    match (prev, next) {
        (Ok(prev_val), Ok(mut next_val)) => {
            if let Some(merged_usage) =
                sum_usage_objects(prev_val.get("usage"), next_val.get("usage"))
                && let Some(obj) = next_val.as_object_mut()
            {
                obj.insert("usage".to_string(), merged_usage);
            }
            Ok(next_val)
        }
        (Err(e), _) | (_, Err(e)) => Err(e),
    }
}

fn sum_usage_objects(a: Option<&Value>, b: Option<&Value>) -> Option<Value> {
    match (a.and_then(Value::as_object), b.and_then(Value::as_object)) {
        (Some(ma), Some(mb)) => {
            let mut out = serde_json::Map::new();
            for key in [
                "inputTokens",
                "outputTokens",
                "cachedReadTokens",
                "cachedWriteTokens",
                "thoughtTokens",
                "totalTokens",
            ] {
                let va = ma.get(key).and_then(Value::as_u64).unwrap_or(0);
                let vb = mb.get(key).and_then(Value::as_u64).unwrap_or(0);
                if ma.contains_key(key) || mb.contains_key(key) {
                    out.insert(key.to_string(), json!(va.saturating_add(vb)));
                }
            }
            Some(Value::Object(out))
        }
        (Some(ma), None) => Some(Value::Object(ma.clone())),
        (None, Some(mb)) => Some(Value::Object(mb.clone())),
        (None, None) => None,
    }
}

async fn finalize_process_exit(ctx: &ReaderContext) {
    ctx.alive.store(false, Ordering::Release);

    let child_opt = lock_unpoison(&ctx.child).take();
    let status = if let Some(mut child) = child_opt {
        match tokio::time::timeout(EXIT_REAP_GRACE, child.wait()).await {
            Ok(Ok(st)) => {
                ctx.pid.store(0, Ordering::Release);
                st.to_string()
            }
            Ok(Err(err)) => format!("wait error: {err}"),
            Err(_) => {
                if ctx.pid.swap(0, Ordering::AcqRel) != 0 {
                    ctx.tree.kill();
                }
                let _ = child.start_kill();
                "killed after EOF".to_string()
            }
        }
    } else {
        ctx.pid.store(0, Ordering::Release);
        "exited".to_string()
    };

    tokio::task::yield_now().await;
    let stderr_tail = lock_unpoison(&ctx.stderr_tail).as_lossy_string();

    {
        let mut info = lock_unpoison(&ctx.exit_info);
        *info = Some(ExitInfo {
            status: status.clone(),
            stderr_tail: stderr_tail.clone(),
        });
    }

    let err = RpcError::Exited {
        command: ctx.command_label.clone(),
        status,
        stderr_tail,
    };

    let pending: Vec<_> = lock_unpoison(&ctx.pending).drain().collect();
    for (_, tx) in pending {
        let _ = tx.send(Err(err.clone()));
    }

    let turns: Vec<_> = {
        let mut active = lock_unpoison(&ctx.active_turns);
        active.prompt_ids.clear();
        active.by_session.drain().collect()
    };
    for (_, entry) in turns {
        entry.inbox.finish(Err(err.clone()));
    }
}

fn trim_ascii_whitespace(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map_or(start, |i| i + 1);
    &bytes[start..end]
}
