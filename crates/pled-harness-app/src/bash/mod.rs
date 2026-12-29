//! Client-side bash mode execution (`!` prompt prefix).
//!
//! # Architecture Decision
//! The command is executed by the CLIENT, locally — its output goes to the GUI only
//! and never into the model's context. This is a deliberate decision, not an oversight.
//! The model never sees bash commands or their outputs, preserving context budget
//! and maintaining strict separation between client operations and model turns.

pub mod complete;

#[cfg(test)]
#[path = "mod_tests.rs"]
mod mod_tests;

use pled_harness_types::SessionId;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use tokio::io::AsyncReadExt;

pub use complete::{BASH_HISTORY_CAP, record_history};

/// Daemon/executable environment injected into client-side `!cmd` shells so
/// commands such as `!pled image`, `!pled video`, and `!pled doc` work directly.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BashEnv {
    pub exe: Option<PathBuf>,
    pub socket: Option<PathBuf>,
    pub session: Option<SessionId>,
}

/// Compute environment variable overrides for a `!cmd` child process.
/// `PLED_SESSION` is emitted only alongside `PLED_SOCKET` so a remote client
/// never points a local CLI binary at the wrong daemon socket.
pub fn env_overrides(env: &BashEnv, base_path: Option<&OsStr>) -> Vec<(String, OsString)> {
    let mut vars = Vec::new();
    if let Some(socket) = &env.socket {
        vars.push(("PLED_SOCKET".to_string(), socket.as_os_str().to_owned()));
        if let Some(session) = &env.session {
            vars.push((
                "PLED_SESSION".to_string(),
                OsString::from(session.to_string()),
            ));
        }
    }
    if let Some(exe) = &env.exe {
        vars.push(("PLED_EXE".to_string(), exe.as_os_str().to_owned()));
        if let Some(dir) = exe.parent().filter(|p| !p.as_os_str().is_empty()) {
            let mut entries: Vec<PathBuf> = base_path
                .filter(|p| !p.is_empty())
                .map(|p| std::env::split_paths(p).collect())
                .unwrap_or_default();
            if !entries.iter().any(|p| p == dir) {
                entries.push(dir.to_path_buf());
                match std::env::join_paths(entries) {
                    Ok(joined) => vars.push(("PATH".to_string(), joined)),
                    Err(err) => log::warn!("bash-mode: could not update PATH: {err}"),
                }
            }
        }
    }
    vars
}

/// Programs that require a terminal and cannot run in the GUI's capture mode.
pub const INTERACTIVE_PROGRAMS: &[&str] = &[
    "vim", "vi", "nvim", "nano", "emacs", "kak", "top", "htop", "btop", "less", "more", "man",
    "tig", "lazygit", "tmux", "screen", "gdb", "lldb", "ssh", "fzf",
];

/// Maximum bytes kept from captured bash output. Keeps tail when exceeded.
pub const BASH_OUTPUT_CAP_BYTES: usize = 64 * 1024; // 64 KiB

/// Checks whether the prompt text is in bash mode (leading `!`).
pub fn is_bash_mode(text: &str) -> bool {
    text.starts_with('!')
}

/// Extracts the bash command string from the prompt (without the leading `!`).
pub fn command_text(text: &str) -> &str {
    text.strip_prefix('!').unwrap_or(text).trim()
}

/// Identifies interactive requests so the GUI can decline them before capture.
///
/// Rule:
/// 1. If the user prefixed the command with an extra `!` (e.g. `!!my_command`), it requests
///    interactive execution.
/// 2. If the first word (program basename) matches `INTERACTIVE_PROGRAMS`.
pub fn is_interactive(cmd: &str) -> bool {
    let trimmed = cmd.trim();
    if trimmed.starts_with('!') {
        return true;
    }
    let first_word = trimmed
        .split_whitespace()
        .next()
        .unwrap_or("")
        .split('/')
        .next_back()
        .unwrap_or("");

    INTERACTIVE_PROGRAMS.contains(&first_word)
}

/// Result of a locally executed bash command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BashOutput {
    pub command: String,
    pub output: String,
    pub exit_code: Option<i32>,
    pub truncated: bool,
}

/// Truncate raw process output keeping the tail.
pub fn truncate_output(bytes: &[u8], cap_bytes: usize) -> (String, bool) {
    if bytes.len() <= cap_bytes {
        (String::from_utf8_lossy(bytes).into_owned(), false)
    } else {
        let tail_bytes = &bytes[bytes.len() - cap_bytes..];
        let tail_str = String::from_utf8_lossy(tail_bytes);
        let note = format!("[output truncated: kept last {cap_bytes} bytes]\n");
        (format!("{note}{tail_str}"), true)
    }
}

/// Get the user's shell: `$SHELL`, falling back to `/bin/sh`.
#[cfg(not(windows))]
fn user_shell() -> String {
    std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string())
}

/// `cmd` as a process, and the name of the shell it runs in for error messages. Windows has
/// no POSIX shell: the command runs in the embedded one, as a `bash` tool task does.
fn shell_command(cmd: &str) -> (tokio::process::Command, String) {
    #[cfg(windows)]
    {
        (
            pled_harness_exec::shell::task_std_command(cmd).into(),
            "the embedded shell".to_string(),
        )
    }
    #[cfg(not(windows))]
    {
        let shell = user_shell();
        let mut command = tokio::process::Command::new(&shell);
        command.arg("-c").arg(cmd);
        (command, shell)
    }
}

async fn read_capped_tail<R>(mut reader: R, cap: usize) -> (Vec<u8>, bool)
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut output = Vec::with_capacity(cap);
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        let read = match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        if output.len().saturating_add(read) > cap {
            let remove = output.len().saturating_add(read) - cap;
            output.drain(..remove.min(output.len()));
            truncated = true;
        }
        output.extend_from_slice(&chunk[..read]);
    }
    (output, truncated)
}

type CapturedStream = (Vec<u8>, bool);

#[cfg(unix)]
const SIGKILL: i32 = 9;

#[cfg(unix)]
unsafe extern "C" {
    fn killpg(pgrp: i32, sig: i32) -> i32;
}

async fn abort_reader(handle: &mut tokio::task::JoinHandle<CapturedStream>) {
    handle.abort();
    let _ = handle.await;
}

async fn terminate_child(child: &mut tokio::process::Child, _pid: Option<u32>) {
    #[cfg(unix)]
    if let Some(pid) = _pid {
        unsafe {
            let _ = killpg(pid as i32, SIGKILL);
        }
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
}

pub async fn run_captured(
    cmd: &str,
    cwd: &Path,
    cancel_rx: tokio::sync::oneshot::Receiver<()>,
) -> Result<BashOutput, String> {
    run_captured_with_env(cmd, cwd, &BashEnv::default(), cancel_rx).await
}

pub async fn run_captured_with_env(
    cmd: &str,
    cwd: &Path,
    env: &BashEnv,
    mut cancel_rx: tokio::sync::oneshot::Receiver<()>,
) -> Result<BashOutput, String> {
    let (mut command, shell) = shell_command(cmd);
    command
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let base_path = std::env::var_os("PATH");
    for (key, value) in env_overrides(env, base_path.as_deref()) {
        command.env(key, value);
    }
    // The GUI has no console to run a `!cmd` in.
    pled_harness_sys::hide_console_window_tokio(&mut command);
    #[cfg(unix)]
    command.process_group(0);

    let mut child = command
        .spawn()
        .map_err(|e| format!("failed to spawn {shell}: {e}"))?;
    let child_pid = child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let mut stdout_handle = tokio::spawn(async move {
        if let Some(r) = stdout {
            read_capped_tail(r, BASH_OUTPUT_CAP_BYTES).await
        } else {
            (Vec::new(), false)
        }
    });
    let mut stderr_handle = tokio::spawn(async move {
        if let Some(r) = stderr {
            read_capped_tail(r, BASH_OUTPUT_CAP_BYTES).await
        } else {
            (Vec::new(), false)
        }
    });

    let wait_result = tokio::select! {
        result = child.wait() => result.map(Some),
        _ = &mut cancel_rx => Ok(None),
    };

    match wait_result {
        Ok(Some(status)) => {
            let stdout_result =
                tokio::time::timeout(std::time::Duration::from_secs(3), &mut stdout_handle).await;
            let stderr_result =
                tokio::time::timeout(std::time::Duration::from_secs(3), &mut stderr_handle).await;
            let (stdout_bytes, stdout_truncated) = match stdout_result {
                Ok(result) => result.unwrap_or_default(),
                Err(_) => {
                    abort_reader(&mut stdout_handle).await;
                    (Vec::new(), true)
                }
            };
            let (stderr_bytes, stderr_truncated) = match stderr_result {
                Ok(result) => result.unwrap_or_default(),
                Err(_) => {
                    abort_reader(&mut stderr_handle).await;
                    (Vec::new(), true)
                }
            };

            let mut combined = stdout_bytes;
            combined.extend_from_slice(&stderr_bytes);
            let (output, truncated) = truncate_output(&combined, BASH_OUTPUT_CAP_BYTES);
            Ok(BashOutput {
                command: cmd.to_string(),
                output,
                exit_code: status.code(),
                truncated: truncated || stdout_truncated || stderr_truncated,
            })
        }
        Ok(None) => {
            terminate_child(&mut child, child_pid).await;
            abort_reader(&mut stdout_handle).await;
            abort_reader(&mut stderr_handle).await;
            Ok(BashOutput {
                command: cmd.to_string(),
                output: "[cancelled by user]\n".to_string(),
                exit_code: Some(130),
                truncated: false,
            })
        }
        Err(error) => {
            terminate_child(&mut child, child_pid).await;
            abort_reader(&mut stdout_handle).await;
            abort_reader(&mut stderr_handle).await;
            Err(format!("child wait failed: {error}"))
        }
    }
}
