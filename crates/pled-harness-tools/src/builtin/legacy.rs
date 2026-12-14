//! Tools that left the model's tool list, kept as hidden names: a model that continues a
//! session whose history holds a call to one of them may call it again, and the call must
//! still run. They are never offered (no definition, no dispatcher line), so they cost no
//! prefix tokens.
//!
//! - Merged tools ([`MERGED`]) are not registered any more:
//!   [`crate::ToolRegistry::unwrap_call`] rewrites a call to one into a call of the tool that
//!   replaced it, before permissions, hooks, the transcript or the tool see it. The user's
//!   config that names the old tool keeps working: [`disabled_as`] (`tools.<name>.enabled`),
//!   [`rule_covers`] (permission rules) and [`old_names`] (hook matchers).
//! - Hidden tools ([`HIDDEN`]) stay registered and callable but are left out of the
//!   definitions: their job has no equivalent on the tool that took their place.

use serde_json::{Map, Value};

use super::{bash, memory, multi_edit};

/// Old name of a merged tool, the tool that replaced it, and how its arguments move.
struct Merged {
    old: &'static str,
    now: &'static str,
    /// `(key, value)` added to the arguments (`memory`'s `action`).
    set: Option<(&'static str, &'static str)>,
    /// `(from, to)`: the argument that was renamed.
    rename: Option<(&'static str, &'static str)>,
    /// `tools.<old>.enabled = false` switches the replacement off too: the old name gated
    /// one part of it, and a part cannot be switched off alone any more.
    disables: bool,
    /// A permission rule naming the old tool covers the replacement. Only for a tool that
    /// asked for permission itself (`memory_write` on the project scope): a rule on a tool
    /// that never asked matched nothing, and must not start to match the replacement's
    /// asks (an allow rule on `memory_read` is not an allow rule on writing), and `util`'s
    /// rules must not reach every `bash` call.
    rules: bool,
}

/// One of the `memory_*` tools: `action` is the one it became; `asks` when it could ask for
/// permission (a write to the project store).
const fn memory_tool(old: &'static str, action: &'static str, asks: bool) -> Merged {
    Merged {
        old,
        now: memory::NAME,
        set: Some(("action", action)),
        rename: None,
        disables: true,
        rules: asks,
    }
}

const MERGED: &[Merged] = &[
    memory_tool("memory_write", "write", true),
    memory_tool("memory_recall", "recall", false),
    memory_tool("memory_read", "recall", false),
    memory_tool("memory_list", "list", false),
    memory_tool("memory_forget", "forget", false),
    // `util` ran a pipeline of read-only utilities without a shell; `bash` runs the same
    // pipelines in-process and anything else in its shell.
    Merged {
        old: "util",
        now: bash::NAME,
        set: None,
        rename: Some(("cmd", "command")),
        disables: false,
        rules: false,
    },
];

/// Registered tools the model is not offered: `multi_edit` changes several files with all
/// their anchors checked first, which `edit` (one file, or one replacement over a glob)
/// cannot express, so it cannot be folded into `edit`. The model has `edit` calls in
/// parallel instead (one lazy line and a routing choice saved on every request); a session
/// that already used `multi_edit` can call it again.
pub const HIDDEN: &[&str] = &[multi_edit::NAME];

/// Whether `name` is registered but not offered ([`HIDDEN`]).
pub fn is_hidden(name: &str) -> bool {
    HIDDEN.contains(&name)
}

/// The tool that replaced `old`, if `old` is a merged tool's name.
pub fn replacement(old: &str) -> Option<&'static str> {
    MERGED.iter().find(|m| m.old == old).map(|m| m.now)
}

/// The tool a config entry `tools.<old>.enabled = false` switches off in place of `old`.
pub fn disabled_as(old: &str) -> Option<&'static str> {
    MERGED
        .iter()
        .find(|m| m.old == old && m.disables)
        .map(|m| m.now)
}

/// Whether a permission rule written for the tool `rule_tool` covers a call of `tool`:
/// `memory_write` rules cover `memory`.
pub fn rule_covers(rule_tool: &str, tool: &str) -> bool {
    MERGED
        .iter()
        .any(|m| m.rules && m.old == rule_tool && m.now == tool)
}

/// The names the call `input` of `tool` went by before the merge, for a hook matcher
/// written for them: `memory` `{"action": "recall"}` was `memory_recall` and `memory_read`.
pub fn old_names(tool: &str, input: &Value) -> Vec<&'static str> {
    MERGED
        .iter()
        .filter(|m| m.now == tool)
        .filter(|m| {
            m.set
                .is_some_and(|(key, value)| input.get(key).and_then(Value::as_str) == Some(value))
        })
        .map(|m| m.old)
        .collect()
}

/// The tool name a plugin hook is told for the call `input` of `tool`: the name the call had
/// before the merge (`memory_write` for `memory` `write`), so a plugin that guards or logs
/// by name keeps seeing what it was written for; any other call under its own name.
pub fn plugin_name(tool: &str, input: &Value) -> String {
    old_names(tool, input)
        .first()
        .map_or_else(|| tool.to_string(), |old| (*old).to_string())
}

/// `input` of a call to the merged tool `old`, as the tool that replaced it takes it.
/// `None` when `old` is not a merged name.
pub fn rewrite(old: &str, input: &Value) -> Option<Value> {
    let merged = MERGED.iter().find(|m| m.old == old)?;
    let mut args: Map<String, Value> = input.as_object().cloned().unwrap_or_default();
    if let Some((from, to)) = merged.rename
        && !args.contains_key(to)
        && let Some(value) = args.remove(from)
    {
        args.insert(to.to_string(), value);
    }
    if let Some((key, value)) = merged.set {
        args.insert(key.to_string(), Value::String(value.to_string()));
    }
    Some(Value::Object(args))
}

#[cfg(test)]
#[path = "legacy_tests.rs"]
mod legacy_tests;
