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
/// `mcpServers: [p]` is load-bearing, verified live against agy 1.5.24: inside
/// a custom agent agy filters session-injected MCP servers unless the server
/// name appears in the agent's frontmatter list — every `tools/call` then
/// fails with "server <name> is not allowed in this context" and the model
/// never even sees the tools. `inheritMcp` does not cover session-injected
/// servers; it only governs inheritance from the user's MCP config.
pub(crate) fn render_agent_file(stable_prompt: &str) -> String {
    let frontmatter = format!(
        "\
---
name: pled
description: Pled Harness managed agent with no built-in tools; only client-provided MCP tools.
mainAgent: true
subagent: false
excludeDefaultComponents: true
inheritMcp: true
tools: []
mcpServers: [{}]
---
",
        crate::MCP_SERVER_NAME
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
