//! Process launching, per-session runtime files, and process-tree teardown.

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tokio::io::{AsyncReadExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::task::JoinHandle;

use super::ClaudeConfig;
use super::framing::{BoundedLineReader, MAX_STDERR_TAIL_BYTES, StderrTail};
use crate::env::CLAUDE_STRIP_ENV;
use crate::launcher;
use crate::process::{ProcessTree, spawn_tree};
use crate::{MCP_SERVER_NAME, SessionSpec, TransportError};

/// Internal `BufReader` capacity for child stdout (64 KiB).
const STDOUT_BUF_CAPACITY: usize = 64 * 1024;

/// Grace window between asking the process tree to stop and killing it.
const TERM_ESCALATION_GRACE: Duration = Duration::from_millis(150);

/// Default environment variables disabling Claude Code's built-in compaction,
/// CLAUDE.md discovery, auto memory, attachments, terminal title, and tool search.
pub(crate) const CLAUDE_ENV: &[(&str, &str)] = &[
    ("DISABLE_AUTO_COMPACT", "1"),
    ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
    ("CLAUDE_CODE_DISABLE_ATTACHMENTS", "1"),
    ("CLAUDE_CODE_DISABLE_TERMINAL_TITLE", "1"),
    ("ENABLE_TOOL_SEARCH", "false"),
];

static FILE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Per-session files written to `runtime_dir` (0700) and deleted on `close`/`Drop`.
#[derive(Debug, Clone)]
pub(crate) struct SessionFiles {
    pub(crate) system_prompt_path: PathBuf,
    pub(crate) mcp_config_path: PathBuf,
}

#[derive(Serialize)]
struct McpConfigDoc<'a> {
    #[serde(rename = "mcpServers")]
    mcp_servers: std::collections::BTreeMap<&'static str, McpStdioEntry<'a>>,
}

#[derive(Serialize)]
struct McpStdioEntry<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    command: String,
    args: &'a [String],
}

impl SessionFiles {
    /// Ensure `runtime_dir` exists with mode `0700` and write the session's
    /// system-prompt and MCP-config files with mode `0600`.
    pub(crate) fn create(runtime_dir: &Path, spec: &SessionSpec) -> Result<Self, TransportError> {
        ensure_runtime_dir(runtime_dir)?;

        let pid = std::process::id();
        let seq = FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let system_prompt_path = runtime_dir.join(format!("claude-{pid}-{seq}.prompt.txt"));
        let mcp_config_path = runtime_dir.join(format!("claude-{pid}-{seq}.mcp.json"));

        let prompt_text = format_system_prompt(&spec.system.stable, &spec.system.dynamic);
        write_private_file(&system_prompt_path, prompt_text.as_bytes())?;

        let mut servers = std::collections::BTreeMap::new();
        if !spec.mcp.command.as_os_str().is_empty() {
            servers.insert(
                MCP_SERVER_NAME,
                McpStdioEntry {
                    kind: "stdio",
                    command: launcher::cli_path(&spec.mcp.command),
                    args: &spec.mcp.args,
                },
            );
        }
        let mcp_json = serde_json::to_vec(&McpConfigDoc {
            mcp_servers: servers,
        })
        .map_err(|err| {
            TransportError::Protocol(format!("failed to serialize mcp config: {err}"))
        })?;

        if let Err(err) = write_private_file(&mcp_config_path, &mcp_json) {
            let _ = std::fs::remove_file(&system_prompt_path);
            return Err(err.into());
        }

        Ok(Self {
            system_prompt_path,
            mcp_config_path,
        })
    }

    pub(crate) fn cleanup(&self) {
        let _ = std::fs::remove_file(&self.system_prompt_path);
        let _ = std::fs::remove_file(&self.mcp_config_path);
    }
}

fn ensure_runtime_dir(dir: &Path) -> std::io::Result<()> {
    pled_harness_sys::create_private_dir(dir)?;
    pled_harness_sys::restrict_dir(dir)
}

fn write_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = pled_harness_sys::open_private(path)?;
    file.write_all(bytes)?;
    file.flush()
}

pub(crate) fn format_system_prompt(stable: &str, dynamic: &str) -> String {
    match (stable.is_empty(), dynamic.is_empty()) {
        (false, false) => format!("{stable}\n\n{dynamic}"),
        (false, true) => stable.to_string(),
        (true, false) => dynamic.to_string(),
        (true, true) => String::new(),
    }
}

/// Format `--allowedTools` argument from unprefixed MCP tool names and optional native search.
pub(crate) fn format_allowed_tools(tools: &[String], native_web_search: bool) -> Option<String> {
    let prefix = format!("mcp__{MCP_SERVER_NAME}__");
    let mut formatted: Vec<String> = tools
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .map(|t| {
            if t.starts_with(&prefix) {
                t.to_string()
            } else {
                format!("{prefix}{t}")
            }
        })
        .collect();
    if native_web_search {
        formatted.push(super::NATIVE_WEB_SEARCH_TOOL.to_string());
    }
    if formatted.is_empty() {
        None
    } else {
        Some(formatted.join(","))
    }
}

/// Build the `claude -p` command with all verified flags and environment variables.
pub(crate) fn build_command(
    config: &ClaudeConfig,
    spec: &SessionSpec,
    files: &SessionFiles,
    resume_id: Option<&str>,
) -> Command {
    let mut cmd = launcher::command(
        &config.command,
        CLAUDE_STRIP_ENV,
        CLAUDE_ENV,
        &config.extra_env,
    );
    cmd.current_dir(&spec.cwd);
    cmd.args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--model",
        &spec.model,
    ]);

    if let Some(effort) = spec.effort {
        cmd.args(["--effort", effort.as_str()]);
    }

    let builtin_tools = if spec.native_web_search {
        super::NATIVE_WEB_SEARCH_TOOL
    } else {
        ""
    };
    cmd.args([
        "--tools",
        builtin_tools,
        "--strict-mcp-config",
        "--mcp-config",
    ]);
    cmd.arg(&files.mcp_config_path);

    let mcp_tools = if spec.mcp.command.as_os_str().is_empty() {
        &[][..]
    } else {
        &spec.mcp.tools[..]
    };
    if let Some(allowed) = format_allowed_tools(mcp_tools, spec.native_web_search) {
        cmd.args(["--allowedTools", &allowed]);
    }

    cmd.args([
        "--setting-sources",
        "",
        "--disable-slash-commands",
        "--system-prompt-file",
    ]);
    cmd.arg(&files.system_prompt_path);

    if let Some(id) = resume_id.filter(|s| !s.is_empty()) {
        cmd.args(["--resume", id]);
    }

    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    cmd
}

/// Shared control handle for a live Claude Code child process.
///
/// Separate from `StdoutReader` so `interrupt()` and `close()` can act while
/// `TurnStream` owns stdout.
pub(crate) struct ProcessControl {
    command_label: String,
    /// The CLI's pid while it is unreaped, 0 after; the tree's group is not ours to signal then.
    pid: AtomicU32,
    tree: ProcessTree,
    pub(crate) stdin: tokio::sync::Mutex<Option<ChildStdin>>,
    child: tokio::sync::Mutex<Child>,
    stderr_tail: Arc<Mutex<StderrTail>>,
    stderr_task: Mutex<Option<JoinHandle<()>>>,
}

impl ProcessControl {
    /// Returns `true` if the child has already exited (non-blocking).
    pub(crate) fn has_exited_sync(&self) -> bool {
        if self.pid.load(Ordering::Acquire) == 0 {
            return true;
        }
        if let Ok(mut guard) = self.child.try_lock()
            && let Ok(Some(_)) = guard.try_wait()
        {
            self.pid.store(0, Ordering::Release);
            return true;
        }
        false
    }

    /// Write one JSON line followed by `\n` and flush stdin.
    pub(crate) async fn write_line(&self, line: &str) -> Result<(), TransportError> {
        use tokio::io::AsyncWriteExt;
        let mut guard = self.stdin.lock().await;
        let stdin = guard
            .as_mut()
            .ok_or_else(|| TransportError::Protocol("process stdin is closed".to_string()))?;
        stdin.write_all(line.as_bytes()).await?;
        stdin.write_all(b"\n").await?;
        stdin.flush().await?;
        Ok(())
    }

    pub(crate) async fn close_stdin(&self) {
        let mut guard = self.stdin.lock().await;
        *guard = None;
    }

    /// Collect exit status and stderr tail when stdout hits EOF unexpectedly.
    pub(crate) async fn collect_exit(&self) -> TransportError {
        let status_str = {
            let mut child = self.child.lock().await;
            match tokio::time::timeout(Duration::from_secs(1), child.wait()).await {
                Ok(Ok(status)) => {
                    self.pid.store(0, Ordering::Release);
                    status.to_string()
                }
                Ok(Err(err)) => format!("wait error: {err}"),
                Err(_) => {
                    if self.pid.swap(0, Ordering::AcqRel) != 0 {
                        self.tree.kill();
                    }
                    let _ = child.kill().await;
                    match child.wait().await {
                        Ok(status) => status.to_string(),
                        Err(err) => format!("killed after EOF ({err})"),
                    }
                }
            }
        };

        // Give the stderr drain task a brief moment to flush final bytes at exit.
        let handle = self.stderr_task.lock().ok().and_then(|mut g| g.take());
        if let Some(handle) = handle {
            let _ = tokio::time::timeout(Duration::from_millis(200), handle).await;
        }

        let stderr_tail = self
            .stderr_tail
            .lock()
            .map(|t| t.to_string_lossy())
            .unwrap_or_default();

        TransportError::Exited {
            command: self.command_label.clone(),
            status: status_str,
            stderr_tail,
        }
    }

    /// Close stdin, wait briefly for graceful exit, then stop the process tree: ask, then kill.
    pub(crate) async fn shutdown_graceful(&self, grace: Duration) {
        self.close_stdin().await;
        {
            let mut child = self.child.lock().await;
            match tokio::time::timeout(grace, child.wait()).await {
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
                }
            }
        }
        self.abort_stderr_task();
    }

    /// Synchronous best-effort kill for `Drop` paths (no `.await`).
    pub(crate) fn kill_sync(&self) {
        if self.pid.swap(0, Ordering::AcqRel) != 0 {
            self.tree.kill();
        }
        if let Ok(mut guard) = self.stdin.try_lock() {
            *guard = None;
        }
        if let Ok(mut guard) = self.child.try_lock() {
            let _ = guard.start_kill();
        }
        self.abort_stderr_task();
    }

    fn abort_stderr_task(&self) {
        if let Ok(mut guard) = self.stderr_task.lock()
            && let Some(handle) = guard.take()
        {
            handle.abort();
        }
    }
}

impl Drop for ProcessControl {
    fn drop(&mut self) {
        self.kill_sync();
    }
}

pub(crate) struct SpawnedProcess {
    pub(crate) ctl: Arc<ProcessControl>,
    pub(crate) reader: BoundedLineReader<BufReader<ChildStdout>>,
}

/// Spawn the Claude Code CLI process and attach bounded stdout/stderr readers.
pub(crate) fn spawn_process(
    config: &ClaudeConfig,
    spec: &SessionSpec,
    files: &SessionFiles,
    resume_id: Option<&str>,
    max_line_bytes: usize,
) -> Result<SpawnedProcess, TransportError> {
    let mut cmd = build_command(config, spec, files, resume_id);
    let (mut child, tree) = match spawn_tree(&mut cmd) {
        Ok(spawned) => spawned,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return Err(TransportError::NotInstalled(format!(
                "Claude Code CLI not found: {}",
                config.command.display()
            )));
        }
        Err(err) => {
            return Err(launcher::spawn_error(
                &cmd,
                &config.command.display().to_string(),
                err,
            ));
        }
    };

    let pid = child.id().unwrap_or(0);
    let stdin = child.stdin.take();
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| TransportError::Protocol("child stdout pipe unavailable".to_string()))?;
    let stderr = child.stderr.take();

    let stderr_tail = Arc::new(Mutex::new(StderrTail::new(MAX_STDERR_TAIL_BYTES)));
    let stderr_task = stderr.map(|mut err_pipe| {
        let tail = Arc::clone(&stderr_tail);
        tokio::spawn(async move {
            let mut chunk = [0u8; 2048];
            loop {
                match err_pipe.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Ok(mut guard) = tail.lock() {
                            guard.push(&chunk[..n]);
                        }
                    }
                }
            }
        })
    });

    let ctl = Arc::new(ProcessControl {
        command_label: config.command.display().to_string(),
        pid: AtomicU32::new(pid),
        tree,
        stdin: tokio::sync::Mutex::new(stdin),
        child: tokio::sync::Mutex::new(child),
        stderr_tail,
        stderr_task: Mutex::new(stderr_task),
    });

    let reader = BoundedLineReader::new(
        BufReader::with_capacity(STDOUT_BUF_CAPACITY, stdout),
        max_line_bytes,
    );

    Ok(SpawnedProcess { ctl, reader })
}
