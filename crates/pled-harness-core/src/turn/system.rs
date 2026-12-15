//! Per-agent system prompt inputs. The static part is a constant; the dynamic
//! part is rendered per request against the provider it goes to (it names the
//! request's tools as that provider sends them) from inputs frozen per agent
//! (`prompt::frozen`), so it is byte-stable until the history is rewritten.

use std::path::Path;
use std::sync::Arc;

use pled_harness_types::ToolDefinition;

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

/// The frozen prompt inputs stored for `agent` while they belong to its compaction
/// generation.
fn stored_frozen(agent: &Agent) -> Option<Arc<FrozenPrompt>> {
    let generation = agent.compaction_generation();
    agent
        .frozen_prompt
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .filter(|frozen| frozen.generation == generation)
        .cloned()
}

/// Freshly read frozen prompt inputs for the agent's current compaction generation.
async fn read_frozen(session: &Session, agent: &Agent, cwd: &Path) -> Arc<FrozenPrompt> {
    Arc::new(FrozenPrompt {
        generation: agent.compaction_generation(),
        cache: shared_prompt_cache(session, agent, cwd).await,
        // Read once, like the rest: a SKILL.md added mid-session joins after
        // the next compaction.
        skills: skill_listing(session),
        mcp_revision: session.mcp.cli_revision(),
        mcp_index: pled_harness_mcp::cli_index::render_index(&session.mcp.cli_servers_cached()),
    })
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
    if let Some(frozen) = stored_frozen(agent) {
        return frozen;
    }
    let frozen = read_frozen(session, agent, cwd).await;
    *agent
        .frozen_prompt
        .lock()
        .unwrap_or_else(|p| p.into_inner()) = Some(frozen.clone());
    frozen
}

/// Estimated tokens of what a request to `route` carries besides the history (system
/// prompt and tool definitions), built as the turn builds it and sized by the request's
/// own estimate. For the economy before a turn's first request to a route; `None` when
/// the route cannot be resolved (the turn fails on it itself). Stores nothing: a
/// compaction decided on this size renews the frozen inputs, and the turn reads them after.
pub(crate) async fn request_overhead(
    session: &Session,
    agent: &Agent,
    route: &pled_harness_types::ModelRoute,
) -> Option<u32> {
    let provider = session.resolve_model(route).await.ok()?;
    let frozen = match stored_frozen(agent) {
        Some(frozen) => frozen,
        None => read_frozen(session, agent, &session.meta().cwd).await,
    };
    let tools = session.offered_tools(agent).definitions();
    let req = pled_harness_provider::CompletionRequest {
        system_static: crate::prompt::system_static(session.profile_pin(agent).prompt).to_string(),
        system_dynamic: render_dynamic(session, agent, &frozen, &tools, provider.as_ref()),
        tools,
        ..Default::default()
    };
    Some(req.estimate_input_tokens())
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
