//! System prompt (spec §6.4). Static part first (prefix cache), dynamic part second.

use std::path::Path;

mod frozen;
mod instructions;
mod instructions_info;
pub mod shared;
mod variants;
pub use frozen::FrozenPrompt;
pub use instructions::{
    DEFAULT_MEMORY_CAP_CHARS, INSTRUCTION_FILE_CAP_CHARS, InstructionScan, InstructionSources,
    git_branch, load_instructions, load_instructions_with_memory, load_instructions_with_options,
    load_memory, scan_instructions,
};
pub use instructions_info::{instructions_info, session_instructions_info};
pub use shared::{PromptOpts, shared};
pub use variants::{lazy_tools, system_static};

use pled_harness_provider::Provider;
use pled_harness_types::{EditFormat, ToolDefinition};

/// Agent kinds listed in `## Subagent Kinds` before the "… N more" line.
pub const MAX_LISTED_KINDS: usize = 16;
/// Cap of one agent kind's description in `## Subagent Kinds`.
const KIND_DESCRIPTION_CHARS: usize = 200;

/// Cap of each value in [`environment`] (a path or a branch name).
const ENVIRONMENT_VALUE_CHARS: usize = 300;

/// The environment the model works in: working directory, git branch, date. Not part of
/// the system prompt: those are its most volatile bytes (another project, worktree or day),
/// and a provider that renders the system prompt before the tool schemas would then miss
/// its cache for everything behind them on every new session. It reaches the model as the
/// first `<state_update>` of each history instead (`crate::state_update`).
pub fn environment(cwd: &Path, git_branch: Option<&str>, date: &str) -> String {
    let capped =
        |text: &str| pled_harness_types::state::truncate_chars(text, ENVIRONMENT_VALUE_CHARS);
    let mut out = format!("Working directory: {}", capped(&cwd.display().to_string()));
    if let Some(branch) = git_branch {
        out.push_str(&format!("\nGit branch: {}", capped(branch)));
    }
    out.push_str(&format!("\nDate: {date}."));
    out
}

/// Inputs of the dynamic part.
pub struct DynamicContext<'a> {
    /// The instruction files' content (`[context] instruction_files`), already capped.
    pub instructions: Option<&'a str>,
    /// `true` for subagents (no `agent` tool, report back at the end).
    pub is_subagent: bool,
    /// The pinned skills and the count left to `skill_search`
    /// (`pled_harness_skills::SkillRegistry::listing`).
    pub skills: &'a pled_harness_skills::SkillListing,
    pub skills_enabled: bool,
    /// Rendered `## Subagent Kinds` lines ([`agent_kinds_section`]); shown to
    /// an orchestrator that has the `agent` tool.
    pub agent_kinds: Option<&'a str>,
    /// Rendered `## MCP Servers` body (`pled_harness_mcp::cli_index::render_index`):
    /// the servers used through `pled mcp` in `bash`, shown to an agent that
    /// has `bash`.
    pub mcp_index: Option<&'a str>,
    /// The exact tool definitions sent with this request: sections about a tool
    /// (subagent channels, MCP servers, subagent kinds) appear only when it is sent.
    pub tools: &'a [ToolDefinition],
    /// The provider the request goes to: the subagent role names its channel tools
    /// the way this provider sends them on the wire ([`Provider::wire_tool_name`]).
    pub provider: &'a dyn Provider,
    /// The agent's edit format (its pinned profile): `## Editing` says when to
    /// rewrite a file whole.
    pub edit: EditFormat,
}

/// The project-stable part of the system prompt. Nothing here changes within a session,
/// nor between sessions of one project: the environment, the mode, the plan and the date
/// arrive as `<state_update>` messages in the history (`crate::state_update`), so this
/// part and the tool schemas behind it stay a cache hit.
pub fn system_dynamic(ctx: &DynamicContext<'_>) -> String {
    let mut out = String::new();
    if ctx.is_subagent {
        out.push_str("\n## Subagent Role\n");
        out.push_str(&subagent_role(ctx));
    }

    if let Some(instructions) = ctx.instructions
        && !instructions.trim().is_empty()
    {
        out.push_str("\n## Project Instructions\n");
        out.push_str(
            "Already loaded below; do not search for AGENTS.md, PLED.md or other instruction files.\n",
        );
        out.push_str(instructions);
        out.push('\n');
    }

    if ctx.skills_enabled && !ctx.skills.is_empty() && offers(ctx.tools, "skill") {
        let body = if offers(ctx.tools, "skill_search") {
            ctx.skills.render()
        } else {
            ctx.skills.render_entries()
        };
        if !body.is_empty() {
            out.push_str("\n## Skills\n");
            out.push_str(&body);
        }
    }

    if let Some(index) = ctx.mcp_index
        && ctx.tools.iter().any(|tool| tool.name == "bash")
    {
        out.push_str("\n## MCP Servers\n");
        out.push_str(index);
    }

    if let Some(editing) = editing_section(ctx.edit) {
        out.push_str("\n## Editing\n");
        out.push_str(&editing);
    }

    if let Some(kinds) = ctx.agent_kinds
        && !ctx.is_subagent
        && ctx.tools.iter().any(|tool| tool.name == "agent")
    {
        out.push_str("\n## Subagent Kinds\n");
        out.push_str(kinds);
    }
    // No tool inventory: the request's tool definitions are the inventory (the lazy
    // tools are listed in the dispatcher's), and a second copy here cost every request
    // ~700 tokens.
    match out.strip_prefix('\n') {
        Some(rest) => rest.to_string(),
        None => out,
    }
}

/// The dispatcher advertises its actual subset as `- name(...): summary` lines.
/// Its presence alone (or the variant's lazy list) says nothing about a specific tool.
fn offers(tools: &[ToolDefinition], name: &str) -> bool {
    tools.iter().any(|tool| {
        tool.name == name
            || (tool.name == pled_harness_tools::builtin::lazy::NAME
                && tool.description.lines().any(|line| {
                    line.strip_prefix("- ")
                        .and_then(|signature| signature.split_once('('))
                        .is_some_and(|(listed, _)| listed == name)
                }))
    })
}

/// When the agent rewrites a file whole instead of editing it: `None` for exact
/// edits only, which the static prompt already covers.
fn editing_section(edit: EditFormat) -> Option<String> {
    match edit {
        EditFormat::StrReplace => None,
        EditFormat::StrReplaceThenWholeFile => Some(
            "Edit with exact blocks. When an `edit` does not match, read the file and rewrite it \
             whole with `write` instead of retrying the same block.\n"
                .to_string(),
        ),
        EditFormat::WholeFileUnder { lines } => Some(format!(
            "For a file under {lines} lines, read it and rewrite it whole with `write`; edit \
             longer files with exact blocks.\n"
        )),
        EditFormat::WholeFile => Some(
            "Change a file by reading it and rewriting it whole with `write`; partial edits \
             are not available.\n"
                .to_string(),
        ),
    }
}

/// The subagent's role. The channel tools are named only when the subagent
/// has them (a kind or `tools` list may narrow them away; telling the model
/// to call a tool it lacks costs a failed call), and by their wire names.
fn subagent_role(ctx: &DynamicContext<'_>) -> String {
    let named = |name: &str| {
        ctx.tools
            .iter()
            .any(|tool| tool.name == name)
            .then(|| ctx.provider.wire_tool_name(name).into_owned())
    };
    let mut role = String::from(
        "You are a subagent working on a dedicated subtask. The `agent` tool is not available \
         to you. Focus on completing your assigned prompt and return your findings or results.",
    );
    if let Some(report) = named("report_status") {
        role.push_str(&format!(
            " When you receive a `<status_request>`, call `{report}` with a brief status \
             first, then continue."
        ));
    }
    role.push_str(
        " An `<orchestrator_message>` is an instruction from the orchestrator; where it \
         conflicts with your original brief, it wins.",
    );
    if let Some(ask) = named("ask_parent") {
        role.push_str(&format!(
            " Use `{ask}` only when you are genuinely blocked on a decision the orchestrator \
             or the user must make; otherwise proceed on a reasonable assumption and state it \
             in your report — do not ping-pong."
        ));
    }
    role.push_str(
        " Do not run formatters, linters, project-wide builds or full test suites unless \
         your brief asks: other agents edit this tree concurrently. Scoped checks of your own \
         change are fine.",
    );
    role.push_str(" Your final message is delivered to the orchestrator as your report.\n");
    role
}

/// `- name: description` per kind (description flattened to one line and
/// capped at [`KIND_DESCRIPTION_CHARS`]), at most [`MAX_LISTED_KINDS`] lines,
/// then `- … N more: `agent kinds``. `None` when there are no kinds.
pub fn agent_kinds_section(kinds: &[pled_harness_tools::host::AgentKindDef]) -> Option<String> {
    if kinds.is_empty() {
        return None;
    }
    let mut out = String::new();
    for kind in kinds.iter().take(MAX_LISTED_KINDS) {
        let desc = kind
            .description
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let desc: String = desc.chars().take(KIND_DESCRIPTION_CHARS).collect();
        out.push_str(&format!("- {}: {desc}\n", kind.name));
    }
    if let Some(rest) = kinds.len().checked_sub(MAX_LISTED_KINDS).filter(|&n| n > 0) {
        out.push_str(&format!("- … {rest} more: `agent kinds`\n"));
    }
    Some(out)
}

/// Turn-scoped prompt cache for expensive or filesystem-backed prompt components.
/// Obtained at turn start through [`shared`] (one `Arc` per cwd, shared by all agents; see
/// `prompt/shared.rs` for cap, TTL and invalidation) and reused across all steps of a
/// single turn to preserve provider prefix caching and avoid syscalls.
#[derive(Clone, Debug)]
pub struct TurnPromptCache {
    pub git_branch: Option<String>,
    pub instructions: Option<String>,
    pub date: String,
    /// Rendered `## Subagent Kinds` lines ([`agent_kinds_section`]).
    pub agent_kinds: Option<String>,
}

impl TurnPromptCache {
    /// Last-resort value (a failed blocking build): no branch, no instructions.
    pub fn empty() -> Self {
        Self {
            git_branch: None,
            instructions: None,
            date: chrono::Local::now().format("%Y-%m-%d").to_string(),
            agent_kinds: None,
        }
    }

    /// Invalidation point: compute fresh values at turn start.
    pub fn new(
        cwd: &Path,
        home_config: Option<&Path>,
        instructions_cap_chars: usize,
        memory_cap_chars: usize,
    ) -> Self {
        Self::with_options(
            cwd,
            home_config,
            instructions_cap_chars,
            memory_cap_chars,
            &InstructionSources::default(),
        )
    }

    /// `new` with the instruction files to read (`[context] instruction_files`,
    /// `discover_foreign_instructions`).
    pub fn with_options(
        cwd: &Path,
        home_config: Option<&Path>,
        instructions_cap_chars: usize,
        memory_cap_chars: usize,
        sources: &InstructionSources,
    ) -> Self {
        let git_branch = git_branch(cwd);
        let instructions = load_instructions_with_options(
            cwd,
            home_config,
            instructions_cap_chars,
            memory_cap_chars,
            sources,
        );
        let date = chrono::Local::now().format("%Y-%m-%d").to_string();
        // The dirs `SessionHost::agent_kinds` scans; its warnings are logged
        // there, when the model spawns or lists kinds.
        let global_agents = home_config
            .map(|dir| dir.join("agents"))
            .unwrap_or_else(|| pled_harness_config::Paths::discover().agents_dir());
        let (kinds, _warnings) = pled_harness_tools::host::discover_agent_kinds(&[
            cwd.join(".pled").join("agents"),
            global_agents,
        ]);
        let agent_kinds = agent_kinds_section(&kinds);
        Self {
            git_branch,
            instructions,
            date,
            agent_kinds,
        }
    }
}

#[cfg(test)]
#[path = "prompt_tests.rs"]
mod prompt_tests;

#[cfg(test)]
#[path = "prompt_about_tests.rs"]
mod prompt_about_tests;

#[cfg(test)]
#[path = "prompt_mcp_tests.rs"]
mod prompt_mcp_tests;

#[cfg(test)]
#[path = "prompt/base_request_tests.rs"]
mod base_request_tests;
