//! Stdio reader/writer tasks and JSON-RPC frame dispatch for [`super::rpc::RpcProcess`].

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::{mpsc, oneshot};

use crate::TransportError;
use crate::antigravity::lock_unpoison;
use crate::antigravity::protocol::{
    ACP_ERR_AUTH_REQUIRED, ACP_ERR_REQUEST_CANCELLED, JSONRPC_METHOD_NOT_FOUND, PermissionOption,
    build_permission_response, is_tool_permitted,
};
use crate::process::ProcessTree;

/// Error returned by a JSON-RPC call.
#[derive(Clone, Debug)]
pub(crate) enum RpcError {
    Remote {
        code: i64,
        message: String,
    },
    Exited {
        command: String,
        status: String,
        stderr_tail: String,
    },
    Protocol(String),
}

impl RpcError {
    pub(crate) fn into_transport_error(self, login_hint: &str) -> TransportError {
        match self {
            RpcError::Remote { code, message } => match code {
                ACP_ERR_AUTH_REQUIRED => TransportError::NotSignedIn(format!(
                    "{message} (run `{login_hint}` to sign in)"
                )),
                ACP_ERR_REQUEST_CANCELLED => TransportError::Cancelled,
                _ => TransportError::Remote(message),
            },
            RpcError::Exited {
                command,
                status,
                stderr_tail,
            } => TransportError::Exited {
                command,
                status,
                stderr_tail,
            },
            RpcError::Protocol(msg) => TransportError::Protocol(msg),
        }
    }

    pub(crate) fn is_method_not_found(&self) -> bool {
        matches!(
            self,
            RpcError::Remote {
                code: JSONRPC_METHOD_NOT_FOUND,
                ..
            }
        )
    }
}

/// Items delivered in strict stdout order to an active turn stream.
#[derive(Debug)]
pub(crate) enum TurnMsg {
    Update(Value),
    PromptDone(Result<Value, RpcError>),
}

#[derive(Clone, Debug)]
pub(crate) struct ExitInfo {
    pub(crate) status: String,
    pub(crate) stderr_tail: String,
}

pub(crate) struct ActiveTurnEntry {
    pub(crate) prompt_id: u64,
    pub(crate) tx: mpsc::Sender<TurnMsg>,
}

#[derive(Default)]
pub(crate) struct ActiveTurns {
    pub(crate) by_session: HashMap<String, ActiveTurnEntry>,
    pub(crate) prompt_ids: HashMap<u64, String>,
}

pub(crate) type PendingSender = oneshot::Sender<Result<Value, RpcError>>;
pub(crate) type PendingMap = Arc<StdMutex<HashMap<u64, PendingSender>>>;

const MAX_RPC_LINE_BYTES: usize = 8 * 1024 * 1024;
const MAX_STDERR_TAIL_BYTES: usize = 2048;
const EXIT_REAP_GRACE: Duration = Duration::from_secs(1);

/// Bounded tail buffer (≤ 2 KB) for child stderr output.
#[derive(Default)]
pub(crate) struct StderrTail {
    bytes: VecDeque<u8>,
}

impl StderrTail {
    pub(crate) fn push(&mut self, chunk: &[u8]) {
        if chunk.len() >= MAX_STDERR_TAIL_BYTES {
            self.bytes.clear();
            let start = chunk.len() - MAX_STDERR_TAIL_BYTES;
            self.bytes.extend(&chunk[start..]);
            return;
        }
        let overflow = (self.bytes.len() + chunk.len()).saturating_sub(MAX_STDERR_TAIL_BYTES);
        for _ in 0..overflow {
            self.bytes.pop_front();
        }
        self.bytes.extend(chunk);
    }

    pub(crate) fn as_lossy_string(&self) -> String {
        let slice: Vec<u8> = self.bytes.iter().copied().collect();
        String::from_utf8_lossy(&slice).trim().to_string()
    }
}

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
    pub(crate) session_permissions: Arc<StdMutex<HashMap<String, Vec<String>>>>,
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

        handle_incoming(&ctx, msg).await;
    }

    finalize_process_exit(&ctx).await;
}

async fn handle_incoming(ctx: &ReaderContext, msg: Value) {
    let has_method = msg.get("method").and_then(Value::as_str).is_some();
    let has_id = msg.get("id").is_some_and(|v| !v.is_null());

    if has_method && has_id {
        handle_server_request(ctx, &msg);
        return;
    }

    if has_method {
        handle_notification(ctx, &msg).await;
        return;
    }

    if has_id {
        handle_response(ctx, msg).await;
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
                Some(allowed) => is_tool_permitted(tool_name, allowed),
                None => is_tool_permitted(tool_name, &[]),
            }
        };
        let result = build_permission_response(&options, allow);
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result,
        })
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
        if let Some(tx) = tx_opt {
            // Non-blocking send avoids any stdio pipe deadlock; fall back to a
            // short spawned task only if the bounded outgoing queue is full.
            if let Err(mpsc::error::TrySendError::Full(line)) = tx.try_send(line) {
                tokio::spawn(async move {
                    let _ = tx.send(line).await;
                });
            }
        }
    }
}

async fn handle_notification(ctx: &ReaderContext, msg: &Value) {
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
            .map(|e| (e.prompt_id, e.tx.clone()))
    };
    if let Some((prompt_id, tx)) = target
        && tx.send(TurnMsg::Update(update)).await.is_err()
    {
        let mut turns = lock_unpoison(&ctx.active_turns);
        turns.prompt_ids.remove(&prompt_id);
        if turns
            .by_session
            .get(session_id)
            .is_some_and(|e| e.prompt_id == prompt_id)
        {
            turns.by_session.remove(session_id);
        }
    }
}

async fn handle_response(ctx: &ReaderContext, msg: Value) {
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

    // Check active prompt turn responses first so updates and PromptDone share
    // the exact same FIFO channel. Late responses for cancelled/unregistered
    // prompt ids miss both maps and are silently ignored.
    let turn_tx = {
        let mut turns = lock_unpoison(&ctx.active_turns);
        if let Some(sid) = turns.prompt_ids.remove(&id) {
            if turns
                .by_session
                .get(&sid)
                .is_some_and(|e| e.prompt_id == id)
            {
                turns.by_session.remove(&sid).map(|e| e.tx)
            } else {
                None
            }
        } else {
            None
        }
    };
    if let Some(tx) = turn_tx {
        let _ = tx.send(TurnMsg::PromptDone(parsed)).await;
        return;
    }

    let waiter = lock_unpoison(&ctx.pending).remove(&id);
    if let Some(tx) = waiter {
        let _ = tx.send(parsed);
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

    // Yield once so the stderr reader can finish draining buffered pipe bytes.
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
        let _ = entry.tx.send(TurnMsg::PromptDone(Err(err.clone()))).await;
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
