//! Per-agent system prompt inputs. The static part is a constant; the dynamic
//! part is rendered per request against the provider it goes to (it names the
//! request's tools as that provider sends them) from inputs frozen per agent
//! (`prompt::frozen`), so it is byte-stable until the history is rewritten.

use std::path::Path;
use std::sync::Arc;

use pled_harness_types::{MessageKind, ToolDefinition};

use crate::agent::Agent;
use crate::prompt::{DynamicContext, FrozenPrompt, InstructionSources, PromptOpts};
use crate::session::Session;

/// Shared prompt cache for `cwd` (see `prompt/shared.rs`).
async fn shared_prompt_cache(
    session: &Session,
    agent: &Agent,
    cwd: &Path,
) -> Arc<crate::prompt::TurnPromptCache> {
    let memory_cap_chars = if session.config.memory.enabled {
        session.config.context.memory_cap_chars
    } else {
        0
    };
    let opts = PromptOpts {
        home_config: pled_harness_config::Paths::discover()
            .config_file
            .parent()
            .map(|d| d.to_path_buf()),
        instructions_cap_chars: session.config.context.instructions_cap_chars,
        memory_cap_chars,
        sources: InstructionSources::from_config(&session.config.context),
    };
    crate::prompt::shared(cwd, opts, agent.id().is_main()).await
}

/// The agent's frozen prompt inputs: the stored ones while they belong to the
/// agent's compaction generation, otherwise freshly read (and stored). The
/// first call of an agent reads; a compaction or `/clear` moves the generation
/// and the next call reads again — the one moment the prefix is paid for anyway.
pub(super) async fn frozen_prompt(
    session: &Session,
    agent: &Agent,
    cwd: &Path,
) -> Arc<FrozenPrompt> {
    let generation = agent.compaction_generation();
    if let Some(frozen) = agent
        .frozen_prompt
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .filter(|frozen| frozen.generation == generation)
    {
        return frozen.clone();
    }
    let frozen = Arc::new(FrozenPrompt {
        generation,
        cache: shared_prompt_cache(session, agent, cwd).await,
        // Read once, like the rest: a SKILL.md added mid-session joins after
        // the next compaction.
        skills: skill_listing(session),
        mcp_revision: session.mcp.cli_index_revision(),
        mcp_index: pled_harness_mcp::cli_index::render_index(&session.mcp.cli_servers_cached()),
    });
    *agent
        .frozen_prompt
        .lock()
        .unwrap_or_else(|p| p.into_inner()) = Some(frozen.clone());
    frozen
}

pub(crate) const EMPTY_MCP_INDEX: &str =
    "No MCP servers are currently available through `pled mcp`.";

const MCP_INDEX_START: &str = "<mcp_cli_index>\n";
const MCP_INDEX_END: &str = "\n</mcp_cli_index>";

/// Rebuild only when discovery or the request's actual tool set changes.
pub(crate) fn current_mcp_index(session: &Session, bash: bool) -> String {
    let servers = session.mcp.cli_servers_cached();
    if bash {
        pled_harness_mcp::cli_index::render_index(&servers)
    } else {
        pled_harness_mcp::cli_index::render_unavailable(&servers)
    }
    .unwrap_or_else(|| EMPTY_MCP_INDEX.to_string())
}

pub(crate) fn mcp_index_update(index: &str) -> String {
    format!(
        "MCP CLI index changed. This replaces any earlier MCP CLI index.\n\
         {MCP_INDEX_START}{index}{MCP_INDEX_END}"
    )
}

/// A copied or resumed history may carry a replacement newer than its old prefix.
pub(crate) fn carried_mcp_index(agent: &Agent) -> Option<String> {
    let history = agent.history.lock().unwrap_or_else(|p| p.into_inner());
    history
        .messages
        .iter()
        .rev()
        .filter(|message| message.meta.kind == MessageKind::SystemReminder)
        .find_map(|message| {
            let text = message.text();
            if !text.starts_with("<state_update>\n") {
                return None;
            }
            let (_, rest) = text.split_once(MCP_INDEX_START)?;
            let (index, _) = rest.rsplit_once(MCP_INDEX_END)?;
            Some(
                index
                    .chars()
                    .take(pled_harness_mcp::cli_index::MAX_INDEX_CHARS + 100)
                    .collect(),
            )
        })
}

/// The pinned part of the session's skills, under the configured budget.
fn skill_listing(session: &Session) -> pled_harness_skills::SkillListing {
    let skills = &session.config.skills;
    session
        .skills
        .current()
        .listing(pled_harness_skills::ListingLimits {
            budget_tokens: skills.listing_budget_tokens,
            max_listed: skills.max_listed,
            auto_pinned: skills.auto_pinned,
        })
}

/// The dynamic system-prompt part for one request. `tools` are the exact
/// definitions sent with it, so a section about a tool appears only when the
/// tool is sent.
pub(crate) fn render_dynamic(
    session: &Session,
    agent: &Agent,
    frozen: &FrozenPrompt,
    tools: &[ToolDefinition],
    provider: &dyn pled_harness_provider::Provider,
) -> String {
    crate::prompt::system_dynamic(&DynamicContext {
        instructions: frozen.cache.instructions.as_deref(),
        is_subagent: !agent.id().is_main(),
        skills: &frozen.skills,
        skills_enabled: session.config.skills.enabled,
        agent_kinds: frozen.cache.agent_kinds.as_deref(),
        mcp_index: frozen.mcp_index.as_deref(),
        tools,
        provider,
        edit: session.profile_pin(agent).edit,
    })
}
