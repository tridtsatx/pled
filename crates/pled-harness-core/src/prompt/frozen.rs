//! The dynamic system-prompt inputs, frozen per agent between compactions.
//!
//! The prompt is `S ⊕ D ⊕ H`: the provider caches a prefix, so the moment `D`
//! changes by one byte the whole history `H` behind it is read at full price.
//! `D` therefore reads its filesystem-backed inputs (project instructions and
//! memory, git branch, date, subagent kinds, skills) ONCE per agent and keeps
//! them until the history itself is rewritten (compaction, `/clear`: the
//! compaction generation moves) — the next request pays a cache miss anyway.
//! What changes in between reaches the model as a `<state_update>` message at
//! the end of the history (`crate::state_update`) or, for files, after the next
//! compaction.
//!
//! Owner: [`crate::agent::Agent`], one slot, replaced at the generation change,
//! dropped with the agent. Size: the instructions are capped at build time.

use std::sync::Arc;

use super::TurnPromptCache;

/// One agent's frozen prompt inputs, valid for one compaction generation.
#[derive(Debug)]
pub struct FrozenPrompt {
    /// [`crate::agent::Agent::compaction_generation`] this was built under.
    pub generation: u64,
    pub cache: Arc<TurnPromptCache>,
    /// The `## Skills` list: pinned and most-used skills, within the budget.
    pub skills: pled_harness_skills::SkillListing,
    /// Read before rendering so concurrent discovery invalidates this snapshot.
    pub mcp_revision: u64,
    /// Frozen `## MCP Servers` body; changes are appended to history.
    pub mcp_index: Option<String>,
}
