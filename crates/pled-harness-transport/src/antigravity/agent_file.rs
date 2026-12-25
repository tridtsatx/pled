//! Managed custom agent definition for `agy acp`.
//!
//! Antigravity discovers custom agents under `<workspace>/.agents/agents/<name>.md`
//! when started with `--add-dir <workspace> --agent <name>`. We keep this workspace
//! inside Pled Harness's own `data_dir` (owner-only) so we never touch the user's project.

use std::path::Path;

use tempfile::TempDir;

use crate::TransportError;

/// Agent name passed to `agy acp --agent <name>`.
pub(crate) const AGENT_NAME: &str = "pled";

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
/// - `inheritCustomizations: false` prevents ambient user/workspace skills,
///   rules, plugins, subagents, and MCP servers from leaking into Pled's
///   managed agent while keeping the explicitly declared session `p` server.
pub(crate) fn render_agent_file(stable_prompt: &str) -> String {
    let server = crate::MCP_SERVER_NAME;
    let frontmatter = format!(
        "\
---
name: pled
description: Pled Harness managed agent with no built-in tools; only client-provided MCP tools.
mainAgent: true
subagent: false
excludeDefaultComponents: true
inheritCustomizations: false
tools: []
mcpServers:
  - name: {server}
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
) -> Result<TempDir, TransportError> {
    pled_harness_sys::create_private_dir(data_dir)?;
    pled_harness_sys::restrict_dir(data_dir)?;
    let workspace = tempfile::Builder::new()
        .prefix("workspace-")
        .tempdir_in(data_dir)?;
    let agents = workspace.path().join(".agents/agents");
    pled_harness_sys::create_private_dir(&agents)?;
    pled_harness_sys::write_private_atomic(
        &agents.join(format!("{AGENT_NAME}.md")),
        render_agent_file(stable_prompt).as_bytes(),
    )?;
    Ok(workspace)
}

#[cfg(test)]
#[path = "agent_file_tests.rs"]
mod agent_file_tests;
