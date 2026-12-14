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

use pled_harness_provider::registry::ProviderRegistry;
use pled_harness_tools::ToolRegistry;
use pled_harness_tools::builtin::{context, edit, multi_edit};
use pled_harness_types::{
    Config, EditFormat, Effort, ModelProfile, ModelRoute, ModelTier, PromptVariant, PruningMode,
};

use crate::agent::Agent;
use crate::session::Session;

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
    /// The effective profile of `route` under this session's config (see [`profile_of`]).
    pub fn model_profile(&self, route: &ModelRoute) -> ModelProfile {
        profile_of(&self.config, &self.providers, route)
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
        narrow(tools, pin.edit, pin.hints, pin.prompt)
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
