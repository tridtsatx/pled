//! The core's hooks into opt-in telemetry (`pled-harness-telemetry`): what a finished turn, tool
//! call or provider error is called in a report. Counts and stable names only — never a
//! message, an argument or a command. Each hook returns on one atomic load while telemetry
//! is off, so the turn path pays nothing for it.

use std::collections::HashSet;
use std::sync::OnceLock;

use pled_harness_telemetry::ToolClass;
use pled_harness_types::{ReadConfig, TurnStop, WebConfig};

/// Attribution from the last resolved request, not the agent's overridable route.
/// Only a public model name is retained; custom provider/model names never enter it.
#[derive(Default)]
pub(crate) struct TurnRoute(Option<(&'static str, String)>);

impl TurnRoute {
    fn observe(&mut self, provider: &dyn pled_harness_provider::Provider, model: &str) {
        let public = provider.telemetry_provider();
        if self
            .0
            .as_ref()
            .is_some_and(|(id, name)| Some(*id) == public && name == model)
        {
            return;
        }
        self.0 = public.map(|id| (id, model.to_string()));
    }

    fn labels(&self) -> (&str, &str, bool) {
        match &self.0 {
            Some((provider, model)) => (provider, model, true),
            None => ("custom", "custom", false),
        }
    }
}

/// Capture the immutable provider actually selected, including fallback and Fusion routes.
pub(crate) fn request_resolved(
    agent: &crate::agent::Agent,
    provider: &dyn pled_harness_provider::Provider,
    model: &str,
) {
    if !pled_harness_telemetry::is_enabled() {
        return;
    }
    agent
        .telemetry_route
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .observe(provider, model);
}

/// A turn started: someone is using Pled Harness, so the heartbeat may go out (at most once
/// an hour, and only while `[telemetry] heartbeat` is on).
pub(crate) fn turn_started(agent: &crate::agent::Agent) {
    *agent
        .telemetry_route
        .lock()
        .unwrap_or_else(|p| p.into_inner()) = TurnRoute::default();
    pled_harness_telemetry::heartbeat();
}

/// A turn ended on `route`. Interrupted turns count as turns, not as failures.
pub(crate) fn turn_ended(agent: &crate::agent::Agent, stop: &TurnStop) {
    if !pled_harness_telemetry::is_enabled() {
        return;
    }
    let route = std::mem::take(
        &mut *agent
            .telemetry_route
            .lock()
            .unwrap_or_else(|p| p.into_inner()),
    );
    let (provider, model, builtin) = route.labels();
    let failed = matches!(stop, TurnStop::Failed { .. });
    pled_harness_telemetry::record_turn(provider, model, builtin, failed);
    pled_harness_telemetry::after_turn();
}

/// A call of tool `name` ended. `registered` is whether the registry knew the name (a
/// name the model made up is not a tool). `failed` excludes calls the user or a hook
/// denied: those are decisions, not failures.
pub(crate) fn tool_finished(name: &str, registered: bool, failed: bool) {
    if !registered || !pled_harness_telemetry::is_enabled() {
        return;
    }
    pled_harness_telemetry::record_tool(name, tool_class(name), failed);
    if name == pled_harness_tools::builtin::bash::NAME {
        pled_harness_telemetry::record_bash(failed);
    }
}

/// A provider request or stream failed: counted under the error variant's stable name.
pub(crate) fn provider_error(error: &pled_harness_provider::ProviderError) {
    pled_harness_telemetry::record_error(error.kind());
}

/// The turn task itself died (a panic or an abort).
pub(crate) fn turn_task_crashed() {
    pled_harness_telemetry::record_error("turn_task_crashed");
}

/// MCP tools are `<server>__<tool>`; whatever is neither one of ours nor MCP came from a
/// plugin.
pub(crate) fn tool_class(name: &str) -> ToolClass {
    if builtin_names().contains(name) {
        ToolClass::Builtin
    } else if pled_harness_mcp::split_tool_name(name).is_some() {
        ToolClass::Mcp
    } else {
        ToolClass::Plugin
    }
}

/// Names of Pled Harness's own tools: the builtin list plus the two the daemon registers on its
/// own. Built on the first call, which only happens with telemetry on.
fn builtin_names() -> &'static HashSet<String> {
    static NAMES: OnceLock<HashSet<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names: HashSet<String> = pled_harness_tools::builtin::builtin_tool_list(
            &WebConfig::default(),
            &ReadConfig::default(),
        )
        .iter()
        .map(|tool| tool.name().to_string())
        .collect();
        names.insert(pled_harness_tools::builtin::checkpoint::NAME.to_string());
        names.insert(pled_harness_tools::builtin::skill::NAME.to_string());
        names
    })
}

#[cfg(test)]
#[path = "telemetry_tests.rs"]
mod telemetry_tests;
