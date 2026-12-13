//! Text of `pled mcp list` and `pled mcp describe`: the model-facing view
//! of a server's tools without the JSON schema — name, required and optional
//! parameters with types, one-line descriptions. Every output is capped.

#[cfg(test)]
#[path = "cli_describe_tests.rs"]
mod cli_describe_tests;

use serde_json::Value;

use crate::McpToolInfo;
use crate::cli_index::{cut, one_line};
use crate::mode::Effective;

/// Tools one `describe <server>` lists before "... N more".
pub const MAX_DESCRIBED_TOOLS: usize = 100;
/// Parameters one `describe <server> <tool>` lists, nested ones included.
pub const MAX_DESCRIBED_PARAMS: usize = 60;
/// Chars of one description line.
pub const DESCRIPTION_CHARS: usize = 160;
/// Chars of one whole describe output.
pub const MAX_DESCRIBE_CHARS: usize = 8000;
/// Nested object properties shown under one parameter.
const NESTED_PARAMS: usize = 12;

/// One server of `pled mcp list`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListRow {
    pub name: String,
    pub mode: Effective,
    /// `None` until the server's schema has been listed once.
    pub tools: Option<usize>,
    pub description: String,
}

pub fn render_list(rows: &[ListRow]) -> String {
    if rows.is_empty() {
        return "no MCP servers are configured\n".to_string();
    }
    let mut out = String::new();
    for row in rows {
        let count = match row.tools {
            Some(n) => format!("{n} tools"),
            None => "tools not loaded".to_string(),
        };
        let how = match row.mode {
            Effective::Cli => "via pled mcp",
            Effective::Tools => "native tools",
        };
        let description = if row.description.is_empty() {
            String::new()
        } else {
            format!(": {}", one_line(&row.description, DESCRIPTION_CHARS))
        };
        out.push_str(&format!("{} ({count}, {how}){description}\n", row.name));
    }
    cap_output(out)
}

/// `describe <server>`: one line per tool.
pub fn render_server(server: &str, tools: &[McpToolInfo]) -> String {
    if tools.is_empty() {
        return format!("{server}: no tools\n");
    }
    let mut out = format!("{server}: {} tools\n", tools.len());
    for tool in tools.iter().take(MAX_DESCRIBED_TOOLS) {
        let description = one_line(&tool.description, DESCRIPTION_CHARS);
        let required = required_names(&tool.input_schema);
        let needs = if required.is_empty() {
            String::new()
        } else {
            format!(" (needs {})", required.join(", "))
        };
        if description.is_empty() {
            out.push_str(&format!("- {}{needs}\n", tool.name));
        } else {
            out.push_str(&format!("- {}{needs}: {description}\n", tool.name));
        }
    }
    if tools.len() > MAX_DESCRIBED_TOOLS {
        out.push_str(&format!(
            "- ... {} more not listed\n",
            tools.len() - MAX_DESCRIBED_TOOLS
        ));
    }
    out.push_str(&format!(
        "`pled mcp describe {server} <tool>` shows the parameters.\n"
    ));
    cap_output(out)
}

/// `describe <server> <tool>`: parameters and a call skeleton.
pub fn render_tool(server: &str, tool: &McpToolInfo) -> String {
    let mut out = format!("{server} {}", tool.name);
    let description = one_line(&tool.description, DESCRIPTION_CHARS);
    if !description.is_empty() {
        out.push_str(&format!(": {description}"));
    }
    out.push('\n');
    let schema = &tool.input_schema;
    let required = required_names(schema);
    let properties = schema.get("properties").and_then(Value::as_object);
    match properties.filter(|p| !p.is_empty()) {
        None => out.push_str("parameters: none\n"),
        Some(props) => {
            out.push_str("parameters:\n");
            let mut budget = MAX_DESCRIBED_PARAMS;
            let total = props.len();
            for (name, prop) in props {
                if budget == 0 {
                    break;
                }
                budget -= 1;
                let is_required = required.iter().any(|r| r == name);
                out.push_str(&param_line(name, prop, is_required, "  "));
                nested(&mut out, prop, &mut budget);
            }
            let listed = total.min(MAX_DESCRIBED_PARAMS);
            if total > listed {
                out.push_str(&format!("  ... {} more parameters\n", total - listed));
            }
        }
    }
    out.push_str(&format!(
        "call: pled mcp call {server} {} --json '{}'\n",
        tool.name,
        skeleton(schema, &required)
    ));
    cap_output(out)
}

fn nested(out: &mut String, prop: &Value, budget: &mut usize) {
    let Some(props) = prop.get("properties").and_then(Value::as_object) else {
        return;
    };
    let required = required_names(prop);
    for (name, child) in props.iter().take(NESTED_PARAMS) {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let is_required = required.iter().any(|r| r == name);
        out.push_str(&param_line(name, child, is_required, "    ."));
    }
    if props.len() > NESTED_PARAMS {
        out.push_str(&format!("    ... {} more\n", props.len() - NESTED_PARAMS));
    }
}

fn param_line(name: &str, prop: &Value, required: bool, indent: &str) -> String {
    let need = if required { "required" } else { "optional" };
    let mut line = format!("{indent}{name} ({}, {need})", type_of(prop, 0));
    if let Some(default) = prop.get("default").filter(|d| is_short_scalar(d)) {
        line.push_str(&format!(" [default {default}]"));
    }
    let description = prop
        .get("description")
        .and_then(Value::as_str)
        .map(|d| one_line(d, DESCRIPTION_CHARS))
        .unwrap_or_default();
    if !description.is_empty() {
        line.push_str(&format!(": {description}"));
    }
    line.push('\n');
    line
}

fn is_short_scalar(value: &Value) -> bool {
    match value {
        Value::Bool(_) | Value::Number(_) => true,
        Value::String(s) => s.chars().count() <= 24,
        _ => false,
    }
}

fn required_names(schema: &Value) -> Vec<String> {
    schema
        .get("required")
        .and_then(Value::as_array)
        .map(|names| {
            names
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// A compact type: `string`, `integer`, `array<string>`, `enum: a|b`,
/// `object{x,y}`, `string|null`.
fn type_of(schema: &Value, depth: usize) -> String {
    if let Some(values) = schema.get("enum").and_then(Value::as_array) {
        let shown: Vec<String> = values
            .iter()
            .take(8)
            .map(|v| match v {
                Value::String(s) => cut(s, 24),
                other => cut(&other.to_string(), 24),
            })
            .collect();
        let more = if values.len() > 8 { "|..." } else { "" };
        return format!("enum: {}{more}", shown.join("|"));
    }
    match schema.get("type") {
        Some(Value::String(t)) => single_type(t, schema, depth),
        Some(Value::Array(types)) => types
            .iter()
            .filter_map(Value::as_str)
            .map(|t| single_type(t, schema, depth))
            .collect::<Vec<_>>()
            .join("|"),
        _ => {
            for key in ["anyOf", "oneOf", "allOf"] {
                if let Some(variants) = schema.get(key).and_then(Value::as_array) {
                    let mut names: Vec<String> = variants
                        .iter()
                        .take(4)
                        .map(|v| type_of(v, depth + 1))
                        .collect();
                    names.dedup();
                    return names.join("|");
                }
            }
            "any".to_string()
        }
    }
}

fn single_type(kind: &str, schema: &Value, depth: usize) -> String {
    match kind {
        "array" => {
            let item = schema
                .get("items")
                .filter(|_| depth < 2)
                .map(|items| type_of(items, depth + 1))
                .unwrap_or_else(|| "any".to_string());
            format!("array<{item}>")
        }
        "object" => match schema.get("properties").and_then(Value::as_object) {
            Some(props) if !props.is_empty() && depth == 0 => {
                let names: Vec<&str> = props.keys().take(6).map(String::as_str).collect();
                let more = if props.len() > 6 { ",..." } else { "" };
                format!("object{{{}{more}}}", names.join(","))
            }
            _ => "object".to_string(),
        },
        other => other.to_string(),
    }
}

/// `{"a":"<string>","n":0}` for the required parameters.
fn skeleton(schema: &Value, required: &[String]) -> String {
    let properties = schema.get("properties").and_then(Value::as_object);
    let mut fields = serde_json::Map::new();
    for name in required.iter().take(12) {
        let prop = properties.and_then(|p| p.get(name));
        let placeholder = match prop.and_then(|p| p.get("type")).and_then(Value::as_str) {
            Some("integer" | "number") => Value::from(0),
            Some("boolean") => Value::Bool(false),
            Some("array") => Value::Array(Vec::new()),
            Some("object") => Value::Object(serde_json::Map::new()),
            _ => Value::String("...".to_string()),
        };
        fields.insert(name.clone(), placeholder);
    }
    Value::Object(fields).to_string()
}

/// `text` limited to [`MAX_DESCRIBE_CHARS`], cut at a line end.
fn cap_output(text: String) -> String {
    if text.chars().count() <= MAX_DESCRIBE_CHARS {
        return text;
    }
    let head: String = text.chars().take(MAX_DESCRIBE_CHARS).collect();
    let kept = head.rfind('\n').map_or(head.len(), |end| end + 1);
    format!(
        "{}... output cut at {MAX_DESCRIBE_CHARS} chars; ask for one tool at a time\n",
        &head[..kept]
    )
}
