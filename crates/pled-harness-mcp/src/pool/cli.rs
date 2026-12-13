//! The pool's cli mode: which servers skip the native tool list, the index
//! the prompt shows for them, and the `pled mcp list|describe|call`
//! operations the daemon runs against the one shared pool.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use pled_harness_types::{McpCliOp, McpCliReply, McpMode, truncate_head_tail};
use serde_json::Value;

use super::McpPool;
use crate::blobs::BlobStore;
use crate::cli_describe::{ListRow, render_list, render_server, render_tool};
use crate::cli_index::{CliServer, tool_digest};
use crate::mode::{Effective, resolve_tokens, schema_tokens};
use crate::{McpError, McpToolInfo};

/// `[mcp] mode` and `cli_threshold_tokens`, as the pool applies them.
#[derive(Clone, Copy, Debug)]
pub(super) struct CliPolicy {
    pub default_mode: McpMode,
    pub threshold_tokens: u32,
}

impl Default for CliPolicy {
    fn default() -> Self {
        Self {
            default_mode: McpMode::Auto,
            threshold_tokens: pled_harness_types::DEFAULT_MCP_CLI_THRESHOLD_TOKENS,
        }
    }
}

/// Tool names an unknown-tool error lists.
const NAMES_IN_ERROR: usize = 20;

impl McpPool {
    pub fn set_cli_policy(&self, default_mode: McpMode, threshold_tokens: u32) {
        *self.cli_policy.write().unwrap_or_else(|p| p.into_inner()) = CliPolicy {
            default_mode,
            threshold_tokens,
        };
        self.invalidate_cli_index();
    }

    pub(super) fn invalidate_cli_index(&self) {
        self.cli_revision.fetch_add(1, Ordering::Release);
    }

    /// Read before building the index: a concurrent discovery then invalidates
    /// the snapshot even if it finishes while the index is being rendered.
    pub fn cli_revision(&self) -> u64 {
        self.cli_revision.load(Ordering::Acquire)
    }

    fn policy(&self) -> CliPolicy {
        *self.cli_policy.read().unwrap_or_else(|p| p.into_inner())
    }

    /// `all` without the tools of the servers used through `pled mcp`: what
    /// becomes native tool schemas.
    pub fn native_tools(&self, all: Vec<(String, McpToolInfo)>) -> Vec<(String, McpToolInfo)> {
        let policy = self.policy();
        let mut tokens: HashMap<&str, u32> = HashMap::new();
        for (server, tool) in &all {
            let entry = tokens.entry(server.as_str()).or_default();
            *entry = entry.saturating_add(schema_tokens(std::slice::from_ref(tool)));
        }
        let cli: Vec<String> = tokens
            .iter()
            .filter(|(server, tokens)| {
                let mode = self.mode_of(server, policy);
                resolve_tokens(mode, **tokens, policy.threshold_tokens) == Effective::Cli
            })
            .map(|(server, _)| server.to_string())
            .collect();
        all.into_iter()
            .filter(|(server, _)| !cli.contains(server))
            .collect()
    }

    fn mode_of(&self, server: &str, policy: CliPolicy) -> McpMode {
        self.servers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(server)
            .and_then(|cfg| cfg.mode)
            .unwrap_or(policy.default_mode)
    }

    /// Servers used through `pled mcp`, decided from the schema cache alone
    /// (no server starts): what the prompt's index lists. A server never
    /// listed yet is included only when its mode is explicitly `cli`.
    pub fn cli_servers_cached(&self) -> Vec<CliServer> {
        let policy = self.policy();
        let mut out = Vec::new();
        for (name, cfg) in self.all_server_configs() {
            if !cfg.enabled {
                continue;
            }
            let mode = cfg.mode.unwrap_or(policy.default_mode);
            let tools = self.get_cached_schema(&name, &cfg).map(|s| s.tools);
            let effective = match &tools {
                Some(tools) => resolve_tokens(mode, schema_tokens(tools), policy.threshold_tokens),
                None if mode == McpMode::Cli => Effective::Cli,
                None => Effective::Tools,
            };
            if effective == Effective::Cli {
                out.push(CliServer {
                    description: description_of(cfg.description.as_deref(), tools.as_deref()),
                    tools: tools.as_ref().map(Vec::len),
                    name,
                });
            }
        }
        out
    }

    /// Tools of `server`: the schema cache, else a listing (which starts it).
    async fn tools_of(&self, server: &str) -> Result<Vec<McpToolInfo>, McpError> {
        let cfg = self.server_config(server)?;
        if let Some(schema) = self.get_cached_schema(server, &cfg) {
            return Ok(schema.tools);
        }
        self.list_tools(server).await
    }

    /// One `pled mcp` operation. `out_dir` receives files for non-text
    /// results and over-long text; `output_cap` bounds the printed text.
    pub async fn run_cli(&self, op: &McpCliOp, out_dir: PathBuf, output_cap: usize) -> McpCliReply {
        let result = match op {
            McpCliOp::List => Ok(self.cli_list()),
            McpCliOp::Describe { server, tool } => self.cli_describe(server, tool.as_deref()).await,
            McpCliOp::Call { server, tool, args } => {
                self.cli_call(server, tool, args, out_dir, output_cap).await
            }
        };
        match result {
            Ok(reply) => reply,
            Err(error) => McpCliReply {
                text: error.to_string(),
                is_error: true,
            },
        }
    }

    fn cli_list(&self) -> McpCliReply {
        let policy = self.policy();
        let mut rows = Vec::new();
        for (name, cfg) in self.all_server_configs() {
            if !cfg.enabled {
                continue;
            }
            let tools = self.get_cached_schema(&name, &cfg).map(|s| s.tools);
            let mode = cfg.mode.unwrap_or(policy.default_mode);
            let mode = match &tools {
                Some(tools) => resolve_tokens(mode, schema_tokens(tools), policy.threshold_tokens),
                None if mode == McpMode::Cli => Effective::Cli,
                None => Effective::Tools,
            };
            rows.push(ListRow {
                description: description_of(cfg.description.as_deref(), tools.as_deref()),
                tools: tools.as_ref().map(Vec::len),
                name,
                mode,
            });
        }
        McpCliReply {
            text: render_list(&rows),
            is_error: false,
        }
    }

    async fn cli_describe(
        &self,
        server: &str,
        tool: Option<&str>,
    ) -> Result<McpCliReply, McpError> {
        let tools = self.tools_of(server).await?;
        let text = match tool {
            None => render_server(server, &tools),
            Some(name) => match tools.iter().find(|t| t.name == name) {
                Some(found) => render_tool(server, found),
                None => return Err(unknown_tool(server, name, &tools)),
            },
        };
        Ok(McpCliReply {
            text,
            is_error: false,
        })
    }

    async fn cli_call(
        &self,
        server: &str,
        tool: &str,
        args: &Value,
        out_dir: PathBuf,
        output_cap: usize,
    ) -> Result<McpCliReply, McpError> {
        if !matches!(args, Value::Object(_) | Value::Null) {
            return Err(McpError::Protocol(
                "tool arguments must be a JSON object".to_string(),
            ));
        }
        let result = self.call(server, tool, args.clone()).await?;
        let label = format!("{server}-{tool}");
        let is_error = result.is_error;
        let (text, notes) = tokio::task::spawn_blocking(move || {
            let store = BlobStore::new(out_dir);
            let mut text = result.content;
            let mut notes = Vec::new();
            if text.chars().count() > output_cap {
                match store.save_text(&label, &text) {
                    Ok(saved) => notes.push(format!(
                        "[output cut at {output_cap} chars; full text: {}]",
                        saved.path.display()
                    )),
                    Err(e) => notes.push(format!(
                        "[output cut at {output_cap} chars; not saved: {e}]"
                    )),
                }
                text = truncate_head_tail(&text, output_cap);
            }
            for blob in &result.blobs {
                match store.save(&label, blob) {
                    Ok(saved) => notes.push(format!(
                        "[saved {} {}, {} bytes: {}]",
                        blob.kind,
                        saved.mime,
                        saved.bytes,
                        saved.path.display()
                    )),
                    Err(e) => notes.push(format!("[{} not saved: {e}]", blob.kind)),
                }
            }
            (text, notes)
        })
        .await
        .map_err(|e| McpError::Io(std::io::Error::other(e.to_string())))?;
        let mut text = text;
        for note in notes {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&note);
        }
        Ok(McpCliReply { text, is_error })
    }
}

/// The configured description, else the tool names, else nothing.
fn description_of(configured: Option<&str>, tools: Option<&[McpToolInfo]>) -> String {
    if let Some(text) = configured.map(str::trim).filter(|t| !t.is_empty()) {
        return text.to_string();
    }
    match tools {
        Some(tools) if !tools.is_empty() => {
            let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
            tool_digest(&names)
        }
        _ => String::new(),
    }
}

fn unknown_tool(server: &str, name: &str, tools: &[McpToolInfo]) -> McpError {
    let mut names: Vec<&str> = tools
        .iter()
        .take(NAMES_IN_ERROR)
        .map(|t| t.name.as_str())
        .collect();
    if tools.len() > NAMES_IN_ERROR {
        names.push("...");
    }
    McpError::Protocol(format!(
        "server '{server}' has no tool '{name}'; tools: {}",
        names.join(", ")
    ))
}
