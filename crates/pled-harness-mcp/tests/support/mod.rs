//! Shared by the integration tests: the fake MCP server (`fake_mcp.rs`, built as the crate's
//! `pled-fake-mcp` helper binary) and the config that starts it.

// Each test crate uses a different part of this module.
#![allow(dead_code)]

use std::collections::BTreeMap;

use pled_harness_types::McpServerConfig;

/// The helper binary, built by cargo for every integration test of the crate.
pub const FAKE_MCP: &str = env!("CARGO_BIN_EXE_pled-fake-mcp");

/// A stdio server config that starts the fake server.
pub fn fake_config(lazy: bool, timeout_secs: u64) -> McpServerConfig {
    fake_config_with_env(lazy, timeout_secs, BTreeMap::new())
}

pub fn fake_config_with_env(
    lazy: bool,
    timeout_secs: u64,
    env: BTreeMap<String, String>,
) -> McpServerConfig {
    McpServerConfig {
        command: FAKE_MCP.to_string(),
        env,
        lazy,
        timeout_secs,
        ..Default::default()
    }
}
