use serde_json::json;

use super::*;

fn tool(name: &str, description: &str, schema: serde_json::Value) -> McpToolInfo {
    McpToolInfo {
        name: name.into(),
        description: description.into(),
        input_schema: schema,
    }
}

#[test]
fn schema_tokens_follow_the_chars_over_four_estimate() {
    let t = tool("abcd", "efgh", json!({}));
    // 4 + 4 + len("{}") = 10 chars -> 3 tokens
    assert_eq!(schema_tokens(std::slice::from_ref(&t)), 3);
    assert_eq!(schema_tokens(&[t.clone(), t]), 6);
    assert_eq!(schema_tokens(&[]), 0);
}

#[test]
fn auto_switches_to_cli_strictly_above_the_threshold() {
    let t = tool("abcd", "efgh", json!({}));
    assert_eq!(
        resolve(McpMode::Auto, std::slice::from_ref(&t), 3),
        Effective::Tools
    );
    assert_eq!(
        resolve(McpMode::Auto, std::slice::from_ref(&t), 2),
        Effective::Cli
    );
}

#[test]
fn explicit_modes_ignore_the_size() {
    let big = tool("t", &"x".repeat(100_000), json!({}));
    assert_eq!(
        resolve(McpMode::Tools, std::slice::from_ref(&big), 1),
        Effective::Tools
    );
    assert_eq!(resolve(McpMode::Cli, &[], 1_000_000), Effective::Cli);
    assert_eq!(resolve(McpMode::Auto, &[big], 2000), Effective::Cli);
}

#[test]
fn an_auto_server_without_tools_stays_native() {
    assert_eq!(resolve(McpMode::Auto, &[], 0), Effective::Tools);
}
