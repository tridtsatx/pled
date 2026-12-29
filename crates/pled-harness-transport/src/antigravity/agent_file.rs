//! Managed custom agent definition for `agy acp`.
//!
//! Antigravity discovers custom agents under `<workspace>/.agents/agents/<name>.md`
//! when started with `--add-dir <workspace> --agent <name>`. We keep this workspace
//! inside Pled Harness's own `data_dir` (owner-only) so we never touch the user's project.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tempfile::TempDir;

use crate::TransportError;

/// Agent name passed to `agy acp --agent <name>`.
pub(crate) const AGENT_NAME: &str = "pled";
const PID_FILE: &str = ".pid";
const WORKSPACE_PREFIX: &str = "workspace-";
const ORPHAN_NO_PID_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// Render the custom agent markdown with frontmatter disabling built-in tools
/// and default system components.
///
/// Verified live against `agy 1.5.24`:
/// - `mcpServers` must be a YAML list of objects (`- name: p`), never a list
///   of strings (`[p]`). With `[p]`, `agy` silently fails to parse `pled.md`,
///   logs `Agent "pled" not found, falling back to default`, drops the stable
///   prompt, and exposes all built-in tools (including `schedule`).
/// - Declaring `p` in `mcpServers` is also load-bearing: without it, `agy`
///   filters out the session-injected MCP server inside a custom agent and the
///   model never sees Pled's tools.
/// - `timeoutSeconds` is accepted in the `- name: p` entry on `agy 1.5.24`.
/// - `inheritCustomizations: false` prevents ambient user/workspace skills,
///   rules, plugins, subagents, and MCP servers from leaking into Pled's
///   managed agent while keeping the explicitly declared session `p` server.
pub(crate) fn render_agent_file(
    stable_prompt: &str,
    native_web_search: bool,
    mcp_tool_timeout_secs: u32,
) -> String {
    let server = crate::MCP_SERVER_NAME;
    let timeout_secs = mcp_tool_timeout_secs.clamp(30, 86_400);
    let (description, tools) = if native_web_search {
        (
            "Pled Harness managed agent with client-provided MCP tools and native web search.",
            format!("tools:\n  - {}", super::NATIVE_WEB_SEARCH_TOOL),
        )
    } else {
        (
            "Pled Harness managed agent with no built-in tools; only client-provided MCP tools.",
            "tools: []".to_string(),
        )
    };
    let frontmatter = format!(
        "\
---
name: pled
description: {description}
mainAgent: true
subagent: false
excludeDefaultComponents: true
inheritCustomizations: false
{tools}
mcpServers:
  - name: {server}
    timeoutSeconds: {timeout_secs}
---
"
    );
    if stable_prompt.is_empty() {
        frontmatter
    } else {
        format!("{frontmatter}\n{stable_prompt}\n")
    }
}

/// `--agent` is process-wide. Even overlapping transport instances (config
/// reload) must never rewrite the file another process can still read.
pub(super) fn write_agent_file(
    data_dir: &Path,
    stable_prompt: &str,
    native_web_search: bool,
    mcp_tool_timeout_secs: u32,
) -> Result<TempDir, TransportError> {
    pled_harness_sys::create_private_dir(data_dir)?;
    pled_harness_sys::restrict_dir(data_dir)?;
    let workspace = tempfile::Builder::new()
        .prefix(WORKSPACE_PREFIX)
        .tempdir_in(data_dir)?;
    let agents = workspace.path().join(".agents/agents");
    pled_harness_sys::create_private_dir(&agents)?;
    pled_harness_sys::write_private_atomic(
        &workspace.path().join(PID_FILE),
        std::process::id().to_string().as_bytes(),
    )?;
    pled_harness_sys::write_private_atomic(
        &agents.join(format!("{AGENT_NAME}.md")),
        render_agent_file(stable_prompt, native_web_search, mcp_tool_timeout_secs).as_bytes(),
    )?;
    Ok(workspace)
}

/// Schedules a one-shot background cleanup of stale `workspace-*` directories left
/// behind by a crashed daemon (`SIGKILL` / power loss). Zero idle timers.
pub(super) fn spawn_orphan_cleanup(data_dir: PathBuf) {
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn_blocking(move || {
            cleanup_orphan_workspaces(&data_dir, std::process::id(), SystemTime::now());
        });
    } else {
        cleanup_orphan_workspaces(&data_dir, std::process::id(), SystemTime::now());
    }
}

pub(crate) fn cleanup_orphan_workspaces(data_dir: &Path, current_pid: u32, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(data_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !name_str.starts_with(WORKSPACE_PREFIX) || !path.is_dir() {
            continue;
        }
        let pid_path = path.join(PID_FILE);
        let remove = match std::fs::read_to_string(&pid_path) {
            Ok(raw) => match raw.trim().parse::<u32>() {
                Ok(pid) if pid == current_pid => false,
                Ok(pid) => !is_pid_alive(pid),
                Err(_) => is_older_than(&path, now, ORPHAN_NO_PID_MAX_AGE),
            },
            Err(_) => is_older_than(&path, now, ORPHAN_NO_PID_MAX_AGE),
        };
        if remove {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

fn is_older_than(path: &Path, now: SystemTime, max_age: Duration) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return false;
    };
    now.duration_since(modified).is_ok_and(|age| age >= max_age)
}

#[cfg(unix)]
fn is_pid_alive(pid: u32) -> bool {
    let Ok(raw_pid) = i32::try_from(pid) else {
        return false;
    };
    if raw_pid <= 0 {
        return false;
    }
    // Safety: signal 0 only checks whether the process exists without delivering a signal.
    let rc = unsafe { kill(raw_pid, 0) };
    if rc == 0 {
        return true;
    }
    std::io::Error::last_os_error().raw_os_error() == Some(EPERM)
}

#[cfg(not(unix))]
fn is_pid_alive(_pid: u32) -> bool {
    // Conservatively keep PID-marked directories when liveness cannot be probed cheaply.
    true
}

#[cfg(unix)]
const EPERM: i32 = 1;

#[cfg(unix)]
unsafe extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}

#[cfg(test)]
#[path = "agent_file_tests.rs"]
mod agent_file_tests;
