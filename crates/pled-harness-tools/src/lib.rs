//! Tool trait, `ToolHost` (the only door from tools into the core), and the built-in
//! tool set. Tools never see `Session`; everything they need arrives through
//! [`ToolCtx`].

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod builtin;
pub mod docs;
pub mod hashline;
pub mod host;
pub mod output;
pub mod prompts;
pub mod read_delivery;
pub mod registry;
pub mod test_support;
pub mod threads;
pub mod walk;

#[cfg(test)]
mod test_pdf_worker;

pub use builtin::helpers::canonicalize_best_effort;
pub use builtin::helpers::{
    command_shell, command_shell_flag, shell_command, strip_verbatim_prefix,
};
pub use builtin::{
    builtin_tool_list, builtin_tools, builtin_tools_with, orchestrator_tools, settle_writes,
    subagent_tool_names,
};
pub use host::{
    AgentSpec, ContextHint, LedgerPass, ParentReply, PermissionOutcome, PermissionSubject,
    SendOutcome, SpawnedTask, ToolCtx, ToolHost, UserStop, WaitOutcome, WriteIntent, WriteLock,
};
pub use output::{ToolError, ToolFileSnapshot, ToolOutput};
pub use registry::ToolRegistry;

use std::sync::OnceLock;

use async_trait::async_trait;
use pled_harness_types::ToolDefinition;
use serde_json::Value;

/// What a tool does to the world; drives the permission matrix (spec §6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToolKind {
    /// Reads files or state only.
    ReadOnly,
    /// Writes files inside the workspace.
    Edit,
    /// Runs processes.
    Exec,
    /// Talks to the network.
    Network,
    /// Controls the session itself: plan, agents, background tasks.
    Control,
}

/// Memoised [`ToolDefinition`] owned by the tool that owns the schema.
///
/// `ToolRegistry::definitions()` is called on every model step, and building a
/// definition means assembling a `serde_json::Value` from a `json!` macro and
/// then running [`ensure_common_properties`] over it — for `symbols` that schema
/// is the single most expensive thing on the path. The result is a pure function
/// of `name`/`description`/`schema()`, so it is computed once per tool and
/// cloned (a `ToolDefinition` clone is a few allocations, far cheaper than the
/// build).
///
/// The cell is a `OnceLock` and there is deliberately no `invalidate`. That is a
/// conclusion, not an omission: the definition is a pure function of
/// `name`/`description`/`schema()`, and those come from fields the tool owns for
/// its whole life. A tool whose schema *can* change does not mutate itself — the
/// owner of the tool set re-lists and builds a **new** proxy with a **new**
/// cache (`mcp_tools` after a pool refresh, `plugin_tools` after a host
/// re-scan), so the old object and its cache go out of scope together. A stale
/// schema is therefore not reachable, and an invalidation hook would be a
/// documented way to introduce one.
///
/// `OnceLock` over a lock because there is nothing to clear: the read path is a
/// single atomic load, the write happens once per tool at startup, and
/// `get_or_init` gives the same "first writer wins, both callers see one value"
/// guarantee the hand-rolled version had to assemble from two lock scopes.
#[derive(Debug, Default)]
pub struct DefinitionCache(OnceLock<ToolDefinition>);

impl DefinitionCache {
    pub fn new() -> Self {
        Self(OnceLock::new())
    }

    /// Cached definition, building it with `build` on the first call.
    ///
    /// The closure is not run while the cell is claimed, so a `build` that
    /// re-entered this cache would recurse rather than deadlock. Two threads
    /// racing the very first build may both run it; `get_or_init` keeps the
    /// first value and hands it to both callers, and both were built from the
    /// same schema anyway.
    pub fn get(&self, build: impl FnOnce() -> ToolDefinition) -> ToolDefinition {
        self.0.get_or_init(build).clone()
    }
}

#[async_trait]
pub trait Tool: Send + Sync {
    /// Name sent to the model (snake_case, unique in the registry).
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    /// JSON Schema of the input object. `intent` is added centrally by
    /// [`ensure_common_properties`].
    fn schema(&self) -> Value;
    fn kind(&self) -> ToolKind;

    /// What this call does to the world. [`kind`](Self::kind) for most tools; a tool
    /// with actions of different weight (`memory`: `recall` reads, `write` edits) says
    /// `kind` for its widest action and narrows it here by the input.
    fn kind_of(&self, _input: &Value) -> ToolKind {
        self.kind()
    }

    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError>;

    /// This tool's definition cache, or `None` to not memoise.
    ///
    /// Opt-in rather than required: a tool memoises by holding a
    /// [`DefinitionCache`] field and returning a reference to it, and a tool
    /// with no cache simply leaves this alone and rebuilds its definition per
    /// call. The default is what a test stub or a one-off tool wants; the
    /// built-ins all cache, because [`ToolRegistry::definitions`] runs on every
    /// model step.
    fn definition_cache(&self) -> Option<&DefinitionCache> {
        None
    }

    /// Whether this call may run alongside its neighbours of the same model
    /// step: it changes nothing another call could observe, so their order
    /// does not matter. The turn joins consecutive calls that say yes and runs
    /// the rest one at a time, in call order. Default: reads and network calls.
    fn runs_concurrently(&self, _input: &Value, _cwd: &std::path::Path) -> bool {
        matches!(self.kind(), ToolKind::ReadOnly | ToolKind::Network)
    }

    /// The definition advertised to the model, memoised when the tool holds a
    /// cache (see [`definition_cache`](Self::definition_cache)).
    fn definition(&self) -> ToolDefinition {
        let build = || ToolDefinition {
            name: self.name().to_string(),
            description: self.description().to_string(),
            input_schema: ensure_common_properties(self.schema()),
        };
        match self.definition_cache() {
            Some(cache) => cache.get(build),
            None => build(),
        }
    }
}

pub const INTENT_KEY: &str = "intent";
/// The argument older models still send to lift the output cap. No schema offers it
/// and nothing honours it; `parse_input` and the MCP/plugin paths only strip it.
pub const ACCEPT_LARGE_OUTPUT_KEY: &str = "accept_large_output";

/// The schema every tool definition carries: an object schema keeps its own properties,
/// and one with none gets an optional `intent` (Google's function declarations refuse an
/// object without properties). No call is asked for an `intent` any more: a label on
/// every call cost output tokens and stayed in the history for the rest of the session,
/// while the transcript already titles a call by its tool and key argument
/// (`transcript::tool_title`); one a model still sends is shown. There is no switch for
/// a larger result: the output cap is enforced once, by the turn loop.
pub fn ensure_common_properties(mut schema: Value) -> Value {
    let Some(object) = schema.as_object_mut() else {
        return schema;
    };
    let is_object_schema = object
        .get("type")
        .and_then(Value::as_str)
        .map(|t| t == "object")
        .unwrap_or_else(|| object.contains_key("properties"));
    if !is_object_schema {
        return schema;
    }
    let properties = object
        .entry("properties")
        .or_insert_with(|| Value::Object(serde_json::Map::new()));
    if let Some(properties) = properties.as_object_mut()
        && properties.is_empty()
    {
        properties.insert(
            INTENT_KEY.to_string(),
            serde_json::json!({"type": "string", "description": "Short UI label."}),
        );
    }
    schema
}

/// Pull the model-supplied `intent` out of a tool input.
pub fn intent_of(input: &Value) -> Option<String> {
    input
        .get(INTENT_KEY)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod lib_tests {
    use super::*;

    /// No call is asked for an `intent`; only an object with no properties gets an
    /// optional one, so no provider sees an empty object.
    #[test]
    fn intent_is_never_required_and_only_fills_an_empty_object() {
        let schema = serde_json::json!({"type": "object", "required": ["path"], "properties": {"path": {"type": "string"}}});
        let out = ensure_common_properties(schema.clone());
        assert_eq!(out, schema);

        let empty = ensure_common_properties(serde_json::json!({"type": "object"}));
        assert!(empty["properties"]["intent"].is_object());
        assert!(empty.get("required").is_none());
        assert_eq!(ensure_common_properties(empty.clone()), empty);

        let tools = builtin_tools(&pled_harness_types::WebConfig::default());
        for name in tools.names() {
            let schema = tools
                .get(name)
                .expect("registered")
                .definition()
                .input_schema;
            let required = schema.get("required").and_then(Value::as_array);
            assert!(
                required.is_none_or(|r| r.iter().all(|v| v.as_str() != Some(INTENT_KEY))),
                "{name} requires intent"
            );
        }
    }

    #[test]
    fn no_tool_offers_a_way_around_the_output_cap() {
        let tools = builtin_tools(&pled_harness_types::WebConfig::default());
        for name in tools.names() {
            let definition = tools.get(name).expect("registered").definition();
            assert!(
                definition.input_schema["properties"]
                    .get(ACCEPT_LARGE_OUTPUT_KEY)
                    .is_none(),
                "{name} offers {ACCEPT_LARGE_OUTPUT_KEY}: the cap is applied once, centrally"
            );
        }
    }
}
