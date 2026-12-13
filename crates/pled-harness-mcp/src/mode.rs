//! Which way a server's tools reach the model: native schemas or `pled mcp`
//! in bash. `auto` weighs the schemas against `mcp.cli_threshold_tokens`.

#[cfg(test)]
#[path = "mode_tests.rs"]
mod mode_tests;

use pled_harness_types::McpMode;

use crate::McpToolInfo;

/// The decided mode: `auto` is resolved away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effective {
    Tools,
    Cli,
}

/// Estimated tokens the tools' schemas cost per request: what a provider is
/// sent for each (name, description, input schema), by the harness's chars/4
/// estimator.
pub fn schema_tokens(tools: &[McpToolInfo]) -> u32 {
    tools
        .iter()
        .map(|tool| {
            let chars =
                tool.name.len() + tool.description.len() + tool.input_schema.to_string().len();
            pled_harness_types::estimate_tokens_for_chars(chars)
        })
        .fold(0, u32::saturating_add)
}

/// [`resolve_tokens`] for a tool list.
pub fn resolve(mode: McpMode, tools: &[McpToolInfo], threshold: u32) -> Effective {
    resolve_tokens(mode, schema_tokens(tools), threshold)
}

/// `auto` is `Cli` strictly above `threshold` tokens; a server without tools
/// weighs nothing and stays `Tools`.
pub fn resolve_tokens(mode: McpMode, tokens: u32, threshold: u32) -> Effective {
    match mode {
        McpMode::Tools => Effective::Tools,
        McpMode::Cli => Effective::Cli,
        McpMode::Auto if tokens > threshold => Effective::Cli,
        McpMode::Auto => Effective::Tools,
    }
}
