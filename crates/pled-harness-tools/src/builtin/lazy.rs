//! Lazy tools: offered by name, argument names and one line instead of a full schema,
//! through one dispatcher tool, [`NAME`]. Every schema is re-sent with every request, so a
//! tool most tasks never call costs more as a schema than as a line plus, when it is
//! needed, one `read` of its doc.
//!
//! - Which tools are lazy is the caller's choice ([`crate::ToolRegistry::with_lazy`]: the
//!   core picks them per prompt variant). The registry then sends the dispatcher's
//!   definition ([`dispatcher_definition`]) in place of theirs; the set stays fixed for the
//!   agent's route, so the request prefix stays byte-stable.
//! - `read` `pled://docs/tools/<name>` serves a tool's full description and schema
//!   ([`tool_doc`]).
//! - The turn loop turns a dispatcher call into the call it carries
//!   ([`crate::ToolRegistry::unwrap_call`]) before anything else looks at it, so
//!   permissions, hooks, the transcript and the tool itself see the real tool.

use std::fmt::Write as _;

use pled_harness_types::ToolDefinition;
use serde_json::{Map, Value, json};

use crate::{INTENT_KEY, ensure_common_properties};

/// The dispatcher's name.
pub const NAME: &str = "tool";
/// Prefix of a tool's doc URL, `pled://docs/tools/<name>`.
pub const DOCS_PREFIX: &str = "pled://docs/tools/";

/// Cap of one tool's one-line summary.
const SUMMARY_CHARS: usize = 100;
/// Cap of one tool's argument list.
const SIGNATURE_CHARS: usize = 160;
/// Enum values spelled out in an argument list; longer enums show the name only.
const MAX_ENUM_VALUES: usize = 6;
/// Cap of the dispatcher's description (the lazy sets are fixed lists of ~20 tools,
/// ≈ 3K; the cap only bounds a caller that makes everything lazy).
const MAX_DESCRIPTION_CHARS: usize = 8_000;
/// Cap of a served tool doc.
const MAX_DOC_CHARS: usize = 12_000;

/// The dispatcher's definition, listing `lazy` (in the given order) one line each.
pub fn dispatcher_definition(lazy: &[ToolDefinition]) -> ToolDefinition {
    let mut description = String::from(
        "Call one of these tools: `name` is the tool, `input` its arguments (`?` = optional). \
         `read` `pled://docs/tools/<name>` gives a tool's full description and schema.\n",
    );
    for (listed, def) in lazy.iter().enumerate() {
        let line = format!(
            "- {}({}): {}\n",
            def.name,
            signature(&def.input_schema),
            summary(&def.description)
        );
        if description.len() + line.len() > MAX_DESCRIPTION_CHARS {
            let _ = writeln!(description, "- ... and {} more", lazy.len() - listed);
            break;
        }
        description.push_str(&line);
    }
    ToolDefinition {
        name: NAME.to_string(),
        description: description.trim_end().to_string(),
        input_schema: ensure_common_properties(json!({
            "type": "object",
            "required": ["name", "input"],
            "properties": {
                "name": {"type": "string"},
                "input": {"type": "object"}
            }
        })),
    }
}

/// `(name, input)` of the call a dispatcher `input` carries: `input.input` (an object, or
/// a JSON string of one), else the other top-level arguments; the outer `intent` fills in
/// a missing inner one. `None` without a string `name`.
pub fn unwrap_input(input: &Value) -> Option<(String, Value)> {
    let outer = input.as_object()?;
    let name = outer.get("name")?.as_str()?.to_string();
    let mut inner: Map<String, Value> = match outer.get("input") {
        Some(Value::Object(map)) => map.clone(),
        Some(Value::String(text)) => match serde_json::from_str(text) {
            Ok(Value::Object(map)) => map,
            Ok(_) | Err(_) => Map::new(),
        },
        Some(_) => Map::new(),
        None => outer
            .iter()
            .filter(|(key, _)| key.as_str() != "name")
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    };
    if !inner.contains_key(INTENT_KEY)
        && let Some(intent) = outer.get(INTENT_KEY)
    {
        inner.insert(INTENT_KEY.to_string(), intent.clone());
    }
    Some((name, Value::Object(inner)))
}

/// A tool's full description and argument schema (without `intent`), as served at
/// `pled://docs/tools/<name>`.
pub fn tool_doc(def: &ToolDefinition) -> String {
    let mut schema = def.input_schema.clone();
    if let Some(object) = schema.as_object_mut() {
        if let Some(Value::Object(properties)) = object.get_mut("properties") {
            properties.remove(INTENT_KEY);
        }
        if let Some(Value::Array(required)) = object.get_mut("required") {
            required.retain(|name| name.as_str() != Some(INTENT_KEY));
        }
    }
    let doc = format!(
        "# {}\n{}\n\nArguments (JSON Schema):\n{schema}\n",
        def.name, def.description
    );
    pled_harness_types::truncate_head_tail(&doc, MAX_DOC_CHARS)
}

/// `a, b=x|y, c?`: required arguments first (in `required` order), then the optional
/// ones by name; a required argument's short enum spelled out (an optional one's is in
/// the doc).
/// `intent` is left out (every tool takes it).
fn signature(schema: &Value) -> String {
    let empty = Map::new();
    let properties = schema
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let arg = |name: &str, optional: bool| {
        let mut out = name.to_string();
        if optional {
            out.push('?');
            return out;
        }
        let values = properties
            .get(name)
            .and_then(|p| p.get("enum"))
            .and_then(Value::as_array)
            .filter(|values| values.len() <= MAX_ENUM_VALUES);
        if let Some(values) = values {
            let values: Vec<&str> = values.iter().filter_map(Value::as_str).collect();
            let _ = write!(out, "={}", values.join("|"));
        }
        out
    };
    let mut args: Vec<String> = required
        .iter()
        .filter(|name| **name != INTENT_KEY && properties.contains_key(**name))
        .map(|name| arg(name, false))
        .collect();
    // Sorted here, not in the map's order: a workspace build unifies serde_json's
    // `preserve_order` (agent-client-protocol enables it), which turns the map from
    // sorted into declaration order, and the line must not depend on the build.
    let mut optional: Vec<&str> = properties
        .keys()
        .map(String::as_str)
        .filter(|name| *name != INTENT_KEY && !required.contains(name))
        .collect();
    optional.sort_unstable();
    args.extend(optional.into_iter().map(|name| arg(name, true)));
    let line = args.join(", ");
    if line.chars().count() <= SIGNATURE_CHARS {
        return line;
    }
    let cut: String = line.chars().take(SIGNATURE_CHARS - 4).collect();
    match cut.rfind(", ") {
        Some(at) => format!("{}, ...", &cut[..at]),
        None => format!("{cut}..."),
    }
}

/// First sentence of the first paragraph, whitespace flattened to one line,
/// capped at [`SUMMARY_CHARS`] on a word boundary.
pub fn summary(description: &str) -> String {
    let paragraph = description
        .split("\n\n")
        .find(|p| !p.trim().is_empty())
        .unwrap_or("");
    let line = paragraph.split_whitespace().collect::<Vec<_>>().join(" ");
    // A ". " after "e.g" / "i.e" is not a sentence end.
    let end = line
        .match_indices(". ")
        .map(|(i, _)| i)
        .find(|&i| !line[..i].ends_with("e.g") && !line[..i].ends_with("i.e"));
    let sentence = match end {
        Some(end) => &line[..=end],
        None => line.as_str(),
    };
    if sentence.chars().count() <= SUMMARY_CHARS {
        return sentence.to_string();
    }
    let cut: String = sentence.chars().take(SUMMARY_CHARS - 3).collect();
    let cut = match cut.rfind(char::is_whitespace) {
        Some(space) => &cut[..space],
        None => cut.as_str(),
    };
    format!("{}...", cut.trim_end_matches([' ', ',', ';', ':']))
}

#[cfg(test)]
#[path = "lazy_tests.rs"]
mod lazy_tests;
