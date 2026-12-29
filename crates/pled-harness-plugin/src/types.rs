//! Common types for Pled Harness plugins.

use std::path::PathBuf;

use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::targets::{CallTargets, call_targets};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginKind {
    Lua,
    Wasm,
}

impl std::fmt::Display for PluginKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Lua => write!(f, "lua"),
            Self::Wasm => write!(f, "wasm"),
        }
    }
}

/// Least-privilege permissions declared by a plugin in `[permissions]`.
///
/// Defaults to denying all filesystem, configuration, command execution,
/// network, and environment access.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginPermissions {
    /// Allow `pled.read_file(path)` within bounded paths.
    pub read_file: bool,
    /// Allow `pled.glob(pattern)` within bounded paths.
    pub glob: bool,
    /// Allow `pled.config(key)` with sensitive keys redacted.
    pub config: bool,
    /// Allow `pled.exec(cmd, args?)` with bounded output and timeout.
    pub exec: bool,
    /// Declared network permission (reserved; no Lua network API is exposed).
    pub network: bool,
    /// Declared environment permission (reserved; no raw env API is exposed).
    pub env: bool,
    /// Optional allowlist of command names for `pled.exec`.
    /// Empty allows any command when `exec` is `true`.
    pub allowed_commands: Vec<String>,
    /// Optional path prefixes (relative to cwd or absolute) restricting `read_file` and `glob`.
    /// Empty restricts access to the active `cwd`.
    pub allowed_paths: Vec<String>,
    /// Optional allowlist of config key prefixes for `pled.config`.
    /// Empty allows any non-secret config key when `config` is `true`.
    pub allowed_config_keys: Vec<String>,
}

impl PluginPermissions {
    /// Whether any privileged capability flag is enabled.
    pub fn allows_any_privileged(&self) -> bool {
        self.read_file || self.glob || self.config || self.exec || self.network || self.env
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub name: String,
    pub version: String,
    pub kind: PluginKind,
    #[serde(default)]
    pub entry: Option<PathBuf>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub permissions: PluginPermissions,
}

impl PluginManifest {
    pub fn entry_path(&self) -> PathBuf {
        self.entry.clone().unwrap_or_else(|| match self.kind {
            PluginKind::Lua => PathBuf::from("main.lua"),
            PluginKind::Wasm => PathBuf::from("main.wasm"),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginToolDef {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub schema: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginCommandDef {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", content = "text", rename_all = "snake_case")]
pub enum CommandOutcome {
    InsertText(String),
    SendPrompt(String),
    Nothing,
}

impl<'de> Deserialize<'de> for CommandOutcome {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let val = Value::deserialize(deserializer)?;
        match val {
            Value::Null => Ok(Self::Nothing),
            Value::String(s) => match s.to_ascii_lowercase().as_str() {
                "nothing" => Ok(Self::Nothing),
                _ => Ok(Self::InsertText(s)),
            },
            Value::Object(map) => {
                if let Some(Value::String(s)) =
                    map.get("insert_text").or_else(|| map.get("InsertText"))
                {
                    return Ok(Self::InsertText(s.clone()));
                }
                if let Some(Value::String(s)) =
                    map.get("send_prompt").or_else(|| map.get("SendPrompt"))
                {
                    return Ok(Self::SendPrompt(s.clone()));
                }
                if let Some(Value::String(typ)) = map.get("type") {
                    let text = map
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    match typ.to_ascii_lowercase().as_str() {
                        "insert_text" => return Ok(Self::InsertText(text)),
                        "send_prompt" => return Ok(Self::SendPrompt(text)),
                        "nothing" => return Ok(Self::Nothing),
                        _ => {}
                    }
                }
                if map.contains_key("nothing") || map.contains_key("Nothing") {
                    return Ok(Self::Nothing);
                }
                Ok(Self::Nothing)
            }
            _ => Ok(Self::Nothing),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HookEvent {
    PreToolCall {
        name: String,
        input: Value,
        /// The working directory the call's relative paths are taken against.
        #[serde(default)]
        cwd: PathBuf,
        /// Every file the call names, complete, whatever the tool's argument
        /// shape ([`crate::targets::call_targets`]: absolute, lexically
        /// normalized against `cwd`): a guard checks this rather than
        /// `input.path`, which `multi_edit` (`files[].path`) or `batch` do not
        /// have.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        paths: Vec<String>,
        /// The globs of an `edit` across files (`files`), whose files are only
        /// known once it runs: a guard that cannot judge a glob should deny it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        globs: Vec<String>,
    },
    PostToolCall {
        name: String,
        input: Value,
        output: Value,
    },
    TurnStart,
    TurnEnd {
        duration_ms: u64,
        output_tokens: u64,
    },
    OnMessage {
        role: String,
        text: String,
    },
}

impl HookEvent {
    /// `PreToolCall` for `input` run in `cwd`, with the files it names filled in.
    pub fn pre_tool_call(name: impl Into<String>, input: Value, cwd: PathBuf) -> Self {
        let CallTargets { paths, globs } = call_targets(&input, &cwd);
        Self::PreToolCall {
            name: name.into(),
            input,
            cwd,
            paths,
            globs,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HookResult {
    Continue,
    Deny { reason: String },
    ModifyInput(Value),
}

impl<'de> Deserialize<'de> for HookResult {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let val = Value::deserialize(deserializer)?;
        match val {
            Value::Null => Ok(Self::Continue),
            Value::String(s) => match s.to_ascii_lowercase().as_str() {
                "continue" => Ok(Self::Continue),
                _ => Ok(Self::Deny { reason: s }),
            },
            Value::Object(map) => {
                if let Some(deny_val) = map.get("deny").or_else(|| map.get("Deny")) {
                    match deny_val {
                        Value::Bool(false) | Value::Null => {}
                        Value::Bool(true) => {
                            let reason = map
                                .get("reason")
                                .or_else(|| map.get("message"))
                                .and_then(Value::as_str)
                                .unwrap_or("denied")
                                .to_string();
                            return Ok(Self::Deny { reason });
                        }
                        Value::String(r) => return Ok(Self::Deny { reason: r.clone() }),
                        Value::Object(sub) => {
                            let reason = sub
                                .get("reason")
                                .or_else(|| sub.get("message"))
                                .and_then(Value::as_str)
                                .unwrap_or("denied")
                                .to_string();
                            return Ok(Self::Deny { reason });
                        }
                        other => {
                            return Ok(Self::Deny {
                                reason: other.to_string(),
                            });
                        }
                    }
                }
                if let Some(input_val) = map.get("modify_input").or_else(|| map.get("ModifyInput"))
                    && !input_val.is_null()
                {
                    return Ok(Self::ModifyInput(input_val.clone()));
                }
                if let Some(Value::String(typ)) = map.get("type").or_else(|| map.get("action")) {
                    match typ.to_ascii_lowercase().as_str() {
                        "continue" | "allow" => return Ok(Self::Continue),
                        "deny" | "block" => {
                            let reason = map
                                .get("reason")
                                .or_else(|| map.get("message"))
                                .and_then(Value::as_str)
                                .unwrap_or("denied")
                                .to_string();
                            return Ok(Self::Deny { reason });
                        }
                        "modify_input" | "modify" => {
                            let input = map
                                .get("input")
                                .or_else(|| map.get("modify_input"))
                                .cloned()
                                .unwrap_or(Value::Null);
                            return Ok(Self::ModifyInput(input));
                        }
                        _ => {}
                    }
                }
                if let Some(cont) = map.get("continue") {
                    if cont.as_bool() == Some(false) {
                        let reason = map
                            .get("reason")
                            .or_else(|| map.get("message"))
                            .and_then(Value::as_str)
                            .unwrap_or("denied")
                            .to_string();
                        return Ok(Self::Deny { reason });
                    }
                    return Ok(Self::Continue);
                }
                Ok(Self::Continue)
            }
            _ => Ok(Self::Continue),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginInfo {
    pub name: String,
    pub version: String,
    pub kind: Option<PluginKind>,
    pub description: Option<String>,
    pub tools: Vec<PluginToolDef>,
    pub commands: Vec<PluginCommandDef>,
    pub error: Option<String>,
}

#[cfg(test)]
#[path = "types_tests.rs"]
mod types_tests;
