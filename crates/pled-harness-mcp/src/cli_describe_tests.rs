use serde_json::json;

use super::*;

fn tool(name: &str, description: &str, schema: Value) -> McpToolInfo {
    McpToolInfo {
        name: name.into(),
        description: description.into(),
        input_schema: schema,
    }
}

fn create_issue() -> McpToolInfo {
    tool(
        "create_issue",
        "Create an issue. Needs repo write access.",
        json!({
            "type": "object",
            "required": ["owner", "title"],
            "properties": {
                "owner": {"type": "string", "description": "Repository owner"},
                "title": {"type": "string"},
                "labels": {"type": "array", "items": {"type": "string"}},
                "state": {"enum": ["open", "closed"], "default": "open"},
                "assignee": {"type": ["string", "null"]},
                "milestone": {"anyOf": [{"type": "integer"}, {"type": "string"}]},
                "meta": {"type": "object", "required": ["k"], "properties": {"k": {"type": "string"}, "v": {"type": "number"}}}
            }
        }),
    )
}

#[test]
fn a_tool_lists_required_and_optional_parameters_with_types() {
    let out = render_tool("github", &create_issue());
    assert!(
        out.starts_with("github create_issue: Create an issue.\n"),
        "{out}"
    );
    assert!(
        out.contains("  owner (string, required): Repository owner\n"),
        "{out}"
    );
    assert!(out.contains("  title (string, required)\n"), "{out}");
    assert!(
        out.contains("  labels (array<string>, optional)\n"),
        "{out}"
    );
    assert!(
        out.contains("  state (enum: open|closed, optional) [default \"open\"]\n"),
        "{out}"
    );
    assert!(
        out.contains("  assignee (string|null, optional)\n"),
        "{out}"
    );
    assert!(
        out.contains("  milestone (integer|string, optional)\n"),
        "{out}"
    );
    assert!(out.contains("  meta (object{k,v}, optional)\n"), "{out}");
    assert!(out.contains("    .k (string, required)\n"), "{out}");
    assert!(
        out.contains(
            "call: pled mcp call github create_issue --json '{\"owner\":\"...\",\"title\":\"...\"}'"
        ),
        "{out}"
    );
}

#[test]
fn a_tool_without_parameters_says_so() {
    let out = render_tool("s", &tool("ping", "", json!({"type": "object"})));
    assert!(out.contains("parameters: none"), "{out}");
    assert!(out.contains("--json '{}'"), "{out}");
}

#[test]
fn a_server_lists_one_line_per_tool_with_its_required_names() {
    let out = render_server(
        "github",
        &[create_issue(), tool("ping", "Check.", json!({}))],
    );
    assert!(out.starts_with("github: 2 tools\n"), "{out}");
    assert!(
        out.contains("- create_issue (needs owner, title): Create an issue.\n"),
        "{out}"
    );
    assert!(out.contains("- ping: Check.\n"), "{out}");
    assert!(out.contains("`pled mcp describe github <tool>`"), "{out}");
}

#[test]
fn a_huge_server_is_capped_by_tool_count_and_size() {
    let tools: Vec<McpToolInfo> = (0..250)
        .map(|i| tool(&format!("tool_{i}"), &"d ".repeat(200), json!({})))
        .collect();
    let out = render_server("big", &tools);
    assert!(out.contains("... output cut at 8000 chars"), "{out}");
    assert!(
        out.chars().count() <= MAX_DESCRIBE_CHARS + 80,
        "{}",
        out.len()
    );
    // Few enough bytes to fit: only the tool-count cap shows.
    let short: Vec<McpToolInfo> = (0..250)
        .map(|i| tool(&format!("t{i}"), "", json!({})))
        .collect();
    let out = render_server("big", &short);
    assert!(
        out.contains(&format!(
            "... {} more not listed",
            250 - MAX_DESCRIBED_TOOLS
        )),
        "{out}"
    );
}

#[test]
fn a_tool_with_hundreds_of_parameters_is_capped() {
    let wordy: serde_json::Map<String, Value> = (0..300)
        .map(|i| {
            (
                format!("p{i:03}"),
                json!({"type": "string", "description": "x ".repeat(100)}),
            )
        })
        .collect();
    let out = render_tool(
        "s",
        &tool("wide", "", json!({"type": "object", "properties": wordy})),
    );
    assert!(out.contains("... output cut at 8000 chars"), "{out}");
    assert!(out.chars().count() <= MAX_DESCRIBE_CHARS + 80);

    let terse: serde_json::Map<String, Value> = (0..300)
        .map(|i| (format!("p{i:03}"), json!({"type": "string"})))
        .collect();
    let out = render_tool(
        "s",
        &tool("wide", "", json!({"type": "object", "properties": terse})),
    );
    assert!(
        out.contains(&format!(
            "... {} more parameters",
            300 - MAX_DESCRIBED_PARAMS
        )),
        "{out}"
    );
}

#[test]
fn the_list_shows_mode_count_and_description() {
    let rows = [
        ListRow {
            name: "github".into(),
            mode: Effective::Cli,
            tools: Some(31),
            description: "GitHub. More text.".into(),
        },
        ListRow {
            name: "fs".into(),
            mode: Effective::Tools,
            tools: None,
            description: String::new(),
        },
    ];
    let out = render_list(&rows);
    assert_eq!(
        out,
        "github (31 tools, via pled mcp): GitHub.\nfs (tools not loaded, native tools)\n"
    );
    assert_eq!(render_list(&[]), "no MCP servers are configured\n");
}
