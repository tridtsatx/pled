//! Bounded JSON-RPC 2.0 client handle over an `agy acp` subprocess.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::process::Child;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::TransportError;
use crate::antigravity::inbox::TurnInbox;
use crate::antigravity::lock_unpoison;
use crate::antigravity::protocol::AcpCapabilities;
use crate::antigravity::rpc_io::{ReaderContext, run_stderr_reader, run_stdout_reader, run_writer};
use crate::antigravity::rpc_types::{
    ActiveTurnEntry, ActiveTurns, ExitInfo, PendingMap, RpcError, SessionPermissions, StderrTail,
};
use crate::env::{AGY_STRIP_ENV, AGY_STRIP_PREFIXES, loopback_no_proxy_overrides};
use crate::launcher;
use crate::process::{ProcessTree, spawn_tree};

const OUTGOING_CHANNEL_CAP: usize = 256;
const MAX_PENDING_REQUESTS: usize = 256;
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
const TERM_ESCALATION_GRACE: Duration = Duration::from_millis(150);

struct PromptRegisterGuard<'a> {
    proc: &'a RpcProcess,
    prompt_id: Option<u64>,
}

impl Drop for PromptRegisterGuard<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.prompt_id.take() {
            self.proc.unregister_prompt(id);
        }
    }
}

/// One live (or recently exited) `agy acp` subprocess.
pub(crate) struct RpcProcess {
    pub(super) workspace: tempfile::TempDir,
    command_label: String,
    pid: Arc<AtomicU32>,
    tree: ProcessTree,
    alive: Arc<AtomicBool>,
    exit_info: Arc<StdMutex<Option<ExitInfo>>>,
    child: Arc<StdMutex<Option<Child>>>,
    outgoing_tx: Arc<StdMutex<Option<mpsc::Sender<String>>>>,
    next_id: AtomicU64,
    pending: PendingMap,
    active_turns: Arc<StdMutex<ActiveTurns>>,
    session_permissions: Arc<StdMutex<HashMap<String, SessionPermissions>>>,
    capabilities: StdMutex<AcpCapabilities>,
    tasks: StdMutex<Vec<JoinHandle<()>>>,
}

impl RpcProcess {
    /// Spawns `agy acp` with sanitized env, prefix stripping, and optional loopback `NO_PROXY`.
    pub(super) fn spawn(
        command: &Path,
        args: &[String],
        workspace: tempfile::TempDir,
        forced_env: &[(&str, &str)],
        extra_env: &[(String, String)],
        include_loopback_no_proxy: bool,
    ) -> Result<Arc<Self>, TransportError> {
        let command_label = command.display().to_string();
        let merged_extra;
        let effective_extra = if include_loopback_no_proxy {
            merged_extra = loopback_no_proxy_overrides(extra_env);
            merged_extra.as_slice()
        } else {
            extra_env
        };
        let mut cmd = launcher::command_with_prefixes(
            command,
            AGY_STRIP_ENV,
            AGY_STRIP_PREFIXES,
            forced_env,
            effective_extra,
        );
        cmd.args(args)
            .current_dir(workspace.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let (mut child, tree) = spawn_tree(&mut cmd).map_err(|source| {
            if source.kind() == std::io::ErrorKind::NotFound {
                TransportError::NotInstalled(format!(
                    "{command_label} not found; install Antigravity CLI (`agy`)"
                ))
            } else {
                launcher::spawn_error(&cmd, &command_label, source)
            }
        })?;

        let pid = Arc::new(AtomicU32::new(child.id().unwrap_or(0)));
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| TransportError::Protocol("child stdin pipe unavailable".to_string()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| TransportError::Protocol("child stdout pipe unavailable".to_string()))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| TransportError::Protocol("child stderr pipe unavailable".to_string()))?;

        let (outgoing_tx, outgoing_rx) = mpsc::channel::<String>(OUTGOING_CHANNEL_CAP);
        let outgoing_slot = Arc::new(StdMutex::new(Some(outgoing_tx)));
        let alive = Arc::new(AtomicBool::new(true));
        let exit_info = Arc::new(StdMutex::new(None));
        let child_slot = Arc::new(StdMutex::new(Some(child)));
        let pending = Arc::new(StdMutex::new(HashMap::new()));
        let active_turns = Arc::new(StdMutex::new(ActiveTurns::default()));
        let session_permissions = Arc::new(StdMutex::new(HashMap::new()));
        let stderr_tail = Arc::new(StdMutex::new(StderrTail::default()));

        let writer_handle = tokio::spawn(run_writer(stdin, outgoing_rx));
        let stderr_handle = tokio::spawn(run_stderr_reader(stderr, Arc::clone(&stderr_tail)));
        let reader_handle = tokio::spawn(run_stdout_reader(
            stdout,
            ReaderContext {
                command_label: command_label.clone(),
                pid: Arc::clone(&pid),
                tree: tree.clone(),
                alive: Arc::clone(&alive),
                exit_info: Arc::clone(&exit_info),
                child: Arc::clone(&child_slot),
                stderr_tail: Arc::clone(&stderr_tail),
                outgoing_tx: Arc::clone(&outgoing_slot),
                pending: Arc::clone(&pending),
                active_turns: Arc::clone(&active_turns),
                session_permissions: Arc::clone(&session_permissions),
            },
        ));

        Ok(Arc::new(Self {
            workspace,
            command_label,
            pid,
            tree,
            alive,
            exit_info,
            child: child_slot,
            outgoing_tx: outgoing_slot,
            next_id: AtomicU64::new(1),
            pending,
            active_turns,
            session_permissions,
            capabilities: StdMutex::new(AcpCapabilities::default()),
            tasks: StdMutex::new(vec![writer_handle, stderr_handle, reader_handle]),
        }))
    }

    pub(crate) fn set_capabilities(&self, caps: AcpCapabilities) {
        *lock_unpoison(&self.capabilities) = caps;
    }

    pub(crate) fn capabilities(&self) -> AcpCapabilities {
        lock_unpoison(&self.capabilities).clone()
    }

    /// Check whether the subprocess is still running (non-blocking `try_wait` check).
    pub(crate) fn is_alive(&self) -> bool {
        if !self.alive.load(Ordering::Acquire) {
            return false;
        }
        let mut guard = lock_unpoison(&self.child);
        if let Some(child) = guard.as_mut() {
            match child.try_wait() {
                Ok(Some(status)) => {
                    self.alive.store(false, Ordering::Release);
                    self.pid.store(0, Ordering::Release);
                    let mut info = lock_unpoison(&self.exit_info);
                    if info.is_none() {
                        *info = Some(ExitInfo {
                            status: status.to_string(),
                            stderr_tail: String::new(),
                        });
                    }
                    return false;
                }
                Ok(None) => return true,
                Err(_) => {
                    self.alive.store(false, Ordering::Release);
                    return false;
                }
            }
        }
        self.alive.load(Ordering::Acquire)
    }

    /// Send a JSON-RPC request and await its response.
    pub(crate) async fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
    ) -> Result<Value, RpcError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        {
            let mut map = lock_unpoison(&self.pending);
            if map.len() >= MAX_PENDING_REQUESTS {
                return Err(RpcError::Protocol(format!(
                    "too many concurrent RPC requests ({MAX_PENDING_REQUESTS})"
                )));
            }
            map.insert(id, tx);
        }

        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        if let Err(err) = self.send_json(&payload).await {
            lock_unpoison(&self.pending).remove(&id);
            return Err(err);
        }

        let recv = match timeout {
            Some(dur) => match tokio::time::timeout(dur, rx).await {
                Ok(res) => res,
                Err(_) => {
                    lock_unpoison(&self.pending).remove(&id);
                    return Err(RpcError::Protocol(format!(
                        "{method} timed out after {}s",
                        dur.as_secs()
                    )));
                }
            },
            None => rx.await,
        };

        match recv {
            Ok(result) => result,
            Err(_) => Err(self.exited_error()),
        }
    }

    /// Send a JSON-RPC notification (no response expected).
    pub(crate) async fn notify(&self, method: &str, params: Value) -> Result<(), RpcError> {
        let payload = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        self.send_json(&payload).await
    }

    /// Register a non-blocking [`TurnInbox`] and send `session/prompt`.
    pub(crate) async fn start_prompt(
        &self,
        session_id: &str,
        prompt_blocks: Vec<Value>,
    ) -> Result<(u64, Arc<TurnInbox>), RpcError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let inbox = Arc::new(TurnInbox::new());
        {
            let mut turns = lock_unpoison(&self.active_turns);
            if turns.by_session.contains_key(session_id) {
                return Err(RpcError::Protocol(format!(
                    "session {session_id} already has an active prompt turn"
                )));
            }
            let mut pending_ids = HashSet::new();
            pending_ids.insert(id);
            turns.by_session.insert(
                session_id.to_string(),
                ActiveTurnEntry {
                    prompt_id: id,
                    pending_ids,
                    last_result: None,
                    inbox: Arc::clone(&inbox),
                },
            );
            turns.prompt_ids.insert(id, session_id.to_string());
        }

        let mut guard = PromptRegisterGuard {
            proc: self,
            prompt_id: Some(id),
        };
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "session/prompt",
            "params": {
                "sessionId": session_id,
                "prompt": prompt_blocks,
            }
        });
        self.send_json(&payload).await?;
        guard.prompt_id = None;
        Ok((id, inbox))
    }

    /// Inject a mid-turn steering `session/prompt` into the active turn.
    ///
    /// Live-verified on `agy 1.5.24`: the CLI does NOT reply early to the steer
    /// request — instead it finishes the original prompt and streams the steered
    /// output under the new request id, so we register `steer_id` on the active
    /// turn's `pending_ids` and return once the frame is queued to stdin.
    pub(crate) async fn steer_prompt(
        &self,
        session_id: &str,
        prompt_blocks: Vec<Value>,
    ) -> Result<(), RpcError> {
        let steer_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        {
            let mut turns = lock_unpoison(&self.active_turns);
            let Some(entry) = turns.by_session.get_mut(session_id) else {
                return Err(RpcError::Protocol("no active turn to steer".to_string()));
            };
            entry.pending_ids.insert(steer_id);
            turns.prompt_ids.insert(steer_id, session_id.to_string());
        }

        let payload = json!({
            "jsonrpc": "2.0",
            "id": steer_id,
            "method": "session/prompt",
            "params": {
                "sessionId": session_id,
                "prompt": prompt_blocks,
            }
        });
        if let Err(err) = self.send_json(&payload).await {
            let mut turns = lock_unpoison(&self.active_turns);
            turns.prompt_ids.remove(&steer_id);
            if let Some(entry) = turns.by_session.get_mut(session_id) {
                entry.pending_ids.remove(&steer_id);
            }
            return Err(err);
        }
        Ok(())
    }

    /// Unregister one prompt turn (and any attached mid-turn steer ids).
    pub(crate) fn unregister_prompt(&self, prompt_id: u64) {
        let mut turns = lock_unpoison(&self.active_turns);
        if let Some(sid) = turns.prompt_ids.remove(&prompt_id)
            && turns
                .by_session
                .get(&sid)
                .is_some_and(|entry| entry.prompt_id == prompt_id)
            && let Some(removed) = turns.by_session.remove(&sid)
        {
            for pid in removed.pending_ids {
                turns.prompt_ids.remove(&pid);
            }
        }
    }

    /// Register allowed unprefixed MCP tool names (and native web search) for `session_id`.
    pub(crate) fn set_session_allowed_tools(
        &self,
        session_id: &str,
        mcp_tools: Vec<String>,
        native_web_search: bool,
    ) {
        lock_unpoison(&self.session_permissions).insert(
            session_id.to_string(),
            SessionPermissions {
                mcp_tools,
                native_web_search,
            },
        );
    }

    /// Remove per-session state when a session closes.
    pub(crate) fn unregister_session(&self, session_id: &str) {
        lock_unpoison(&self.session_permissions).remove(session_id);
        let mut turns = lock_unpoison(&self.active_turns);
        if let Some(removed) = turns.by_session.remove(session_id) {
            for pid in removed.pending_ids {
                turns.prompt_ids.remove(&pid);
            }
        }
        turns.prompt_ids.retain(|_, sid| sid != session_id);
    }

    /// Gracefully shut down the subprocess: close stdin, wait briefly, then signal tree.
    pub(crate) async fn shutdown(&self) {
        self.alive.store(false, Ordering::Release);
        let _ = lock_unpoison(&self.outgoing_tx).take();

        let child_opt = lock_unpoison(&self.child).take();
        if let Some(mut child) = child_opt {
            match tokio::time::timeout(SHUTDOWN_GRACE, child.wait()).await {
                Ok(Ok(_)) => {
                    self.pid.store(0, Ordering::Release);
                }
                Ok(Err(_)) | Err(_) => {
                    if self.pid.load(Ordering::Acquire) != 0
                        && self.tree.terminate()
                        && tokio::time::timeout(TERM_ESCALATION_GRACE, child.wait())
                            .await
                            .is_ok()
                    {
                        self.pid.store(0, Ordering::Release);
                    }
                    if self.pid.swap(0, Ordering::AcqRel) != 0 {
                        self.tree.kill();
                    }
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    self.pid.store(0, Ordering::Release);
                }
            }
        }
        self.abort_tasks();
        self.fail_waiters();
    }

    /// Synchronously kill the subprocess and its process tree (used on `Drop`).
    pub(crate) fn kill_now_sync(&self) {
        self.alive.store(false, Ordering::Release);
        let _ = lock_unpoison(&self.outgoing_tx).take();
        if self.pid.swap(0, Ordering::AcqRel) != 0 {
            self.tree.kill();
        }
        if let Some(mut child) = lock_unpoison(&self.child).take() {
            let _ = child.start_kill();
        }
        self.abort_tasks();
    }

    async fn send_json(&self, value: &Value) -> Result<(), RpcError> {
        let mut line = serde_json::to_string(value)
            .map_err(|err| RpcError::Protocol(format!("failed to serialize JSON-RPC: {err}")))?;
        line.push('\n');
        let tx = lock_unpoison(&self.outgoing_tx).clone();
        let Some(tx) = tx else {
            return Err(self.exited_error());
        };
        tx.send(line).await.map_err(|_| self.exited_error())
    }

    fn exited_error(&self) -> RpcError {
        let info = lock_unpoison(&self.exit_info).clone();
        match info {
            Some(info) => RpcError::Exited {
                command: self.command_label.clone(),
                status: info.status,
                stderr_tail: info.stderr_tail,
            },
            None => RpcError::Exited {
                command: self.command_label.clone(),
                status: "closed".to_string(),
                stderr_tail: String::new(),
            },
        }
    }

    fn abort_tasks(&self) {
        let handles: Vec<JoinHandle<()>> = std::mem::take(&mut *lock_unpoison(&self.tasks));
        for handle in handles {
            handle.abort();
        }
    }

    fn fail_waiters(&self) {
        let err = self.exited_error();
        let pending: Vec<_> = lock_unpoison(&self.pending).drain().collect();
        for (_, tx) in pending {
            let _ = tx.send(Err(err.clone()));
        }
        let turns: Vec<_> = {
            let mut active = lock_unpoison(&self.active_turns);
            active.prompt_ids.clear();
            active.by_session.drain().collect()
        };
        for (_, entry) in turns {
            entry.inbox.finish(Err(err.clone()));
        }
    }
}

impl Drop for RpcProcess {
    fn drop(&mut self) {
        self.kill_now_sync();
    }
}
