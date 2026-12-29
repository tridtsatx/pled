//! The harness profile a model runs with (spec `2026-12-11-context-economy-design.md` §5):
//! the built-in profile of the model's tier, the config's `[profiles.<tier>]` over it, and
//! an explicit `context.compaction_threshold` over every ceiling (`Config::model_profile`).
//!
//! The parts that shape the cached prefix — the static prompt variant and the tool set the
//! edit format and the pruning mode offer — are pinned per agent for the route they were resolved on
//! ([`ProfilePin`]): a catalog refresh that re-rates the model mid-session must not rewrite
//! a running agent's prefix. A model switch (another route) resolves them again; that
//! request misses the cache anyway. The rest (ceiling, effort, pruning) follows the live
//! profile.
//!
//! `prompt = "freehand"` is the opt-in minimal profile (`docs/freehand-profile.md`): the
//! tool set is a whitelist (`bash`, `context`), the prompt is the short descriptive one,
//! and compaction is the model's own plus the overflow path (`economy::directed`).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use pled_harness_provider::registry::ProviderRegistry;
use pled_harness_tools::ToolRegistry;
use pled_harness_tools::builtin::{context, edit, multi_edit};
use pled_harness_types::{
    Config, EditFormat, Effort, ModelProfile, ModelRoute, ModelTier, PromptVariant, PruningMode,
    SessionId,
};

use crate::agent::Agent;
use crate::session::Session;

/// Per-session CI controls set via `Attach::New` or `Request::SetProfile`.
/// Kept in a bounded registry (mirroring `style_guard`) so `Session` does not
/// churn unrelated test literals. Removed eagerly in `Core::close_session_locked`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SessionControls {
    pub profile: Option<PromptVariant>,
    pub max_turns: Option<u32>,
    pub max_budget_usd: Option<f64>,
    last_used: u64,
}

const MAX_CONTROL_SESSIONS: usize = 1024;

#[derive(Default)]
struct ControlsRegistry {
    sessions: HashMap<SessionId, SessionControls>,
    tick: u64,
}

static SESSION_CONTROLS: LazyLock<Mutex<ControlsRegistry>> =
    LazyLock::new(|| Mutex::new(ControlsRegistry::default()));

/// Record initial CI controls from `Attach::New` for `session_id`.
pub(crate) fn set_session_controls(
    session_id: &SessionId,
    profile: Option<PromptVariant>,
    max_turns: Option<u32>,
    max_budget_usd: Option<f64>,
) {
    if profile.is_none() && max_turns.is_none() && max_budget_usd.is_none() {
        forget_session_controls(session_id);
        return;
    }
    let mut reg = SESSION_CONTROLS.lock().unwrap_or_else(|p| p.into_inner());
    reg.tick = reg.tick.saturating_add(1);
    let tick = reg.tick;
    if reg.sessions.len() >= MAX_CONTROL_SESSIONS && !reg.sessions.contains_key(session_id) {
        let oldest = reg
            .sessions
            .iter()
            .min_by_key(|(_, v)| v.last_used)
            .map(|(k, _)| k.clone());
        if let Some(key) = oldest {
            reg.sessions.remove(&key);
        }
    }
    reg.sessions.insert(
        session_id.clone(),
        SessionControls {
            profile,
            max_turns,
            max_budget_usd,
            last_used: tick,
        },
    );
}

/// Read the session's CI controls, if any were configured.
pub(crate) fn session_controls(session_id: &SessionId) -> Option<SessionControls> {
    let mut reg = SESSION_CONTROLS.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(entry) = reg.sessions.get(session_id).copied() {
        reg.tick = reg.tick.saturating_add(1);
        let tick = reg.tick;
        if let Some(slot) = reg.sessions.get_mut(session_id) {
            slot.last_used = tick;
        }
        return Some(entry);
    }
    None
}

/// Drop `session_id`'s CI controls (session close / eviction).
pub(crate) fn forget_session_controls(session_id: &SessionId) {
    SESSION_CONTROLS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .sessions
        .remove(session_id);
}

fn evict_oldest_control(reg: &mut ControlsRegistry, session_id: &SessionId) {
    if reg.sessions.len() >= MAX_CONTROL_SESSIONS && !reg.sessions.contains_key(session_id) {
        let oldest = reg
            .sessions
            .iter()
            .min_by_key(|(_, v)| v.last_used)
            .map(|(k, _)| k.clone());
        if let Some(key) = oldest {
            reg.sessions.remove(&key);
        }
    }
}

/// Update only the prompt-profile override for `session_id`, preserving limits.
fn update_session_profile(session_id: &SessionId, profile: Option<PromptVariant>) {
    let mut reg = SESSION_CONTROLS.lock().unwrap_or_else(|p| p.into_inner());
    let current = reg.sessions.get(session_id).copied().unwrap_or_default();
    if profile.is_none() && current.max_turns.is_none() && current.max_budget_usd.is_none() {
        reg.sessions.remove(session_id);
        return;
    }
    reg.tick = reg.tick.saturating_add(1);
    let tick = reg.tick;
    evict_oldest_control(&mut reg, session_id);
    reg.sessions.insert(
        session_id.clone(),
        SessionControls {
            profile,
            max_turns: current.max_turns,
            max_budget_usd: current.max_budget_usd,
            last_used: tick,
        },
    );
}

/// The prefix-shaping part of an agent's profile, for the route it was resolved on.
/// Owner: [`Agent`], one slot, replaced when the agent's route changes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProfilePin {
    route: ModelRoute,
    pub prompt: PromptVariant,
    pub edit: EditFormat,
    /// The model gives context hints (`context` tool, result handles): pruning mode
    /// `ModelMarks` or `RulesWithHints`.
    pub hints: bool,
}

/// The effective profile of `route` under `config`: its tier's profile, Standard when the
/// tier is unknown. The route → tier lookup is kept by the provider registry (see
/// `ProviderRegistry::model_tier`).
pub(crate) fn profile_of(
    config: &Config,
    providers: &ProviderRegistry,
    route: &ModelRoute,
) -> ModelProfile {
    let tier = providers.model_tier(route).unwrap_or(ModelTier::Standard);
    config.model_profile(tier)
}

/// The effort of a session or agent nobody chose one for: `[provider] effort` when the
/// user set it, else the default of `route`'s tier profile.
pub(crate) fn unset_effort(
    config: &Config,
    providers: &ProviderRegistry,
    route: &ModelRoute,
) -> Effort {
    config
        .provider
        .effort
        .unwrap_or_else(|| profile_of(config, providers, route).default_effort)
}

impl Session {
    /// The effective profile of `route` under this session's config and any
    /// active session profile override (see [`profile_of`]).
    pub fn model_profile(&self, route: &ModelRoute) -> ModelProfile {
        let mut profile = profile_of(&self.config, &self.providers, route);
        if let Some(override_variant) = session_controls(&self.id).and_then(|c| c.profile) {
            profile.prompt = override_variant;
        }
        profile
    }

    /// Override (or clear with `None`) this session's prompt profile variant.
    /// Invalidates cached per-agent `profile_pin` entries so the next request
    /// resolves the updated prompt and tool set.
    pub fn set_profile(&self, profile: Option<PromptVariant>) {
        update_session_profile(&self.id, profile);
        let agents: Vec<_> = self
            .agents
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .values()
            .cloned()
            .collect();
        for agent in agents {
            *agent.profile_pin.lock().unwrap_or_else(|p| p.into_inner()) = None;
        }
    }

    /// Check whether this session has reached its `Attach::New` CI limits
    /// (`max_turns` or `max_budget_usd`). Returns a clear terminal message when reached.
    pub(crate) fn check_limits(&self) -> Option<String> {
        let limits = session_controls(&self.id)?;
        let usage = self.usage.read().unwrap_or_else(|p| p.into_inner());
        if let Some(max_turns) = limits.max_turns
            && usage.turns >= max_turns
        {
            return Some(format!(
                "Session stopped: reached max_turns limit ({max_turns})"
            ));
        }
        if let Some(max_budget) = limits.max_budget_usd
            && let Some(spent) = usage.cost_usd
            && spent >= max_budget
        {
            return Some(format!(
                "Session stopped: reached max_budget_usd limit (${spent:.4} >= ${max_budget:.4})"
            ));
        }
        None
    }

    /// `agent`'s pinned prompt variant and edit format, resolved now when the agent has
    /// none yet or runs on another route than the pin's.
    pub(crate) fn profile_pin(&self, agent: &Agent) -> ProfilePin {
        let route = agent.info().model;
        let mut slot = agent.profile_pin.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(pin) = slot.as_ref().filter(|pin| pin.route == route) {
            return pin.clone();
        }
        let profile = self.model_profile(&route);
        let pin = ProfilePin {
            route,
            prompt: profile.prompt,
            edit: profile.edit,
            hints: profile.prompt.is_freehand() || takes_hints(profile.pruning),
        };
        *slot = Some(pin.clone());
        pin
    }

    /// The tools `agent`'s model is offered and may call: its registry, without the
    /// partial-edit tools when its edit format is whole-file only and without `context`
    /// when its pruning mode takes no hints, with its prompt variant's rarely used tools
    /// behind the lazy-tool dispatcher (`prompt::lazy_tools`). Every path that sends or
    /// runs the agent's tools (the request, a cached prefix rebuilt for a summary, the
    /// context breakdown, execution) reads this, so a hidden tool can neither be seen nor
    /// called (also not through `batch`, which resolves through the same snapshot) and a
    /// rebuilt prefix matches the cached one.
    pub(crate) fn offered_tools(&self, agent: &Agent) -> ToolRegistry {
        let pin = self.profile_pin(agent);
        let tools = agent
            .tools
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .snapshot();
        let tools = narrow(tools, pin.edit, pin.hints, pin.prompt);
        let allow_set_effort = self.meta().auto_effort
            == pled_harness_types::AutoEffortMode::SelfTool
            && self.supports_effort_updates_sync(&agent.info().model);
        if allow_set_effort {
            tools
        } else {
            tools.without(pled_harness_tools::builtin::set_effort::NAME)
        }
    }

    pub(crate) fn supports_effort_updates_sync(&self, route: &ModelRoute) -> bool {
        self.providers
            .get(&route.provider)
            .is_some_and(|p| p.supports_effort_updates(&route.model))
    }
}

impl crate::core::Core {
    /// Apply or clear a session's prompt-profile override (`Request::SetProfile`).
    pub(crate) async fn set_profile(
        &self,
        session_id: &SessionId,
        profile: Option<PromptVariant>,
    ) -> Result<(), crate::CoreError> {
        let session = self
            .session(session_id)
            .ok_or_else(|| crate::CoreError::SessionNotFound(session_id.clone()))?;
        session.set_profile(profile);
        Ok(())
    }
}

/// `tools` as a model with `profile` is offered them (see [`Session::offered_tools`]).
#[cfg(test)]
pub(crate) fn offered(tools: ToolRegistry, profile: &ModelProfile) -> ToolRegistry {
    narrow(
        tools,
        profile.edit,
        takes_hints(profile.pruning),
        profile.prompt,
    )
}

fn takes_hints(pruning: PruningMode) -> bool {
    match pruning {
        PruningMode::ModelMarks | PruningMode::RulesWithHints => true,
        PruningMode::Rules | PruningMode::AggressiveRules { .. } => false,
    }
}

fn narrow(
    tools: ToolRegistry,
    edit_format: EditFormat,
    hints: bool,
    prompt: PromptVariant,
) -> ToolRegistry {
    // The freehand profile is a whitelist, not a subtraction.
    if prompt.is_freehand() {
        return pled_harness_tools::builtin::freehand_tools(&tools)
            .with_lazy(crate::prompt::lazy_tools(prompt));
    }
    let tools = match edit_format {
        EditFormat::WholeFile => tools.without(edit::NAME).without(multi_edit::NAME),
        EditFormat::StrReplace
        | EditFormat::StrReplaceThenWholeFile
        | EditFormat::WholeFileUnder { .. } => tools,
    };
    let tools = if hints {
        tools
    } else {
        tools.without(context::NAME)
    };
    tools.with_lazy(crate::prompt::lazy_tools(prompt))
}

#[cfg(test)]
#[path = "profile_tests.rs"]
mod profile_tests;

#[cfg(test)]
#[path = "profile_freehand_tests.rs"]
mod profile_freehand_tests;
