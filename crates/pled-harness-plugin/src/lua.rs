//! Lua plugin implementation using `mlua`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use mlua::chunk::ChunkMode;
use mlua::{Lua, LuaSerdeExt, Value as LuaValue};
use serde_json::Value;

use crate::error::PluginError;
use crate::lua_api::{LuaApiContext, PluginEffect, install_pled_api};
use crate::lua_sandbox::{create_sandboxed_lua, map_lua_error, run_with_lua_timeout};
use crate::runtime::PluginRuntime;
use crate::sink::UiSink;
use crate::types::{
    CommandOutcome, HookEvent, HookResult, PluginCommandDef, PluginKind, PluginManifest,
    PluginPermissions, PluginToolDef,
};
use crate::validate::MAX_LUA_SCRIPT_BYTES;

const BLOCKING_TIMEOUT_GRACE: Duration = Duration::from_millis(100);

pub struct LuaPlugin {
    manifest: PluginManifest,
    tools: Vec<PluginToolDef>,
    commands: Vec<PluginCommandDef>,
    lua: Arc<std::sync::Mutex<Lua>>,
    api_ctx: LuaApiContext,
    timeout: Duration,
}

impl LuaPlugin {
    pub fn load(
        manifest: &PluginManifest,
        entry_path: &Path,
        lua_memory_mb: u32,
        hook_timeout_ms: u64,
        ui_sink: Arc<dyn UiSink>,
    ) -> Result<Self, PluginError> {
        let default_cwd = entry_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let api_ctx = LuaApiContext::new(manifest.permissions.clone(), default_cwd, ui_sink);
        Self::load_with_context(
            manifest,
            entry_path,
            lua_memory_mb,
            hook_timeout_ms,
            api_ctx,
        )
    }

    pub fn load_with_context(
        manifest: &PluginManifest,
        entry_path: &Path,
        lua_memory_mb: u32,
        hook_timeout_ms: u64,
        api_ctx: LuaApiContext,
    ) -> Result<Self, PluginError> {
        let meta = std::fs::metadata(entry_path).map_err(PluginError::Io)?;
        if meta.len() > MAX_LUA_SCRIPT_BYTES {
            return Err(PluginError::Lua(format!(
                "script exceeds maximum size of {MAX_LUA_SCRIPT_BYTES} bytes"
            )));
        }
        let script = std::fs::read_to_string(entry_path).map_err(PluginError::Io)?;
        let timeout = Duration::from_millis(hook_timeout_ms);

        let lua = create_sandboxed_lua()?;
        install_pled_api(&lua, &api_ctx)?;

        let mem_limit_bytes = (lua_memory_mb as usize).saturating_mul(1024 * 1024);
        let _ = lua.set_memory_limit(mem_limit_bytes);

        let script_name = entry_path.to_string_lossy().into_owned();
        let plugin_table: mlua::Table = run_with_lua_timeout(&lua, timeout, |lua| {
            lua.load(&script)
                .set_name(&script_name)
                .set_mode(ChunkMode::Text)
                .eval()
                .map_err(map_lua_error)
        })?;

        let mut tools = Vec::new();
        if let Ok(tools_table) = plugin_table.get::<mlua::Table>("tools") {
            for tool_tab in tools_table.sequence_values::<mlua::Table>().flatten() {
                let name: String = tool_tab.get("name").map_err(map_lua_error)?;
                let description: String = tool_tab.get("description").unwrap_or_default();
                let schema: Value = match tool_tab.get::<LuaValue>("schema") {
                    Ok(v) => lua.from_value(v).unwrap_or(Value::Null),
                    Err(_) => Value::Null,
                };
                tools.push(PluginToolDef {
                    name,
                    description,
                    schema,
                });
            }
        }

        let mut commands = Vec::new();
        if let Ok(commands_table) = plugin_table.get::<mlua::Table>("commands") {
            for cmd_tab in commands_table.sequence_values::<mlua::Table>().flatten() {
                let name: String = cmd_tab.get("name").map_err(map_lua_error)?;
                let description: String = cmd_tab.get("description").unwrap_or_default();
                commands.push(PluginCommandDef { name, description });
            }
        }

        lua.set_named_registry_value("__pled_plugin", plugin_table)
            .map_err(map_lua_error)?;

        Ok(Self {
            manifest: manifest.clone(),
            tools,
            commands,
            lua: Arc::new(std::sync::Mutex::new(lua)),
            api_ctx,
            timeout,
        })
    }

    /// Permissions declared in this plugin's manifest.
    pub fn permissions(&self) -> &PluginPermissions {
        &self.manifest.permissions
    }

    /// Drains UI and log effects recorded by this plugin since the previous drain.
    pub fn drain_effects(&self) -> Vec<PluginEffect> {
        self.api_ctx.drain_effects()
    }

    async fn run_blocking<F, R>(&self, f: F) -> Result<R, PluginError>
    where
        F: FnOnce(&Lua) -> Result<R, PluginError> + Send + 'static,
        R: Send + 'static,
    {
        let lua_arc = self.lua.clone();
        let timeout = self.timeout;

        let task = tokio::task::spawn_blocking(move || {
            let lua = lua_arc
                .lock()
                .map_err(|e| PluginError::Lua(e.to_string()))?;
            run_with_lua_timeout(&lua, timeout, f)
        });

        match tokio::time::timeout(timeout.saturating_add(BLOCKING_TIMEOUT_GRACE), task).await {
            Ok(Ok(res)) => res,
            Ok(Err(join_err)) => Err(PluginError::Lua(join_err.to_string())),
            Err(_) => Err(PluginError::Timeout),
        }
    }
}

#[async_trait]
impl PluginRuntime for LuaPlugin {
    fn name(&self) -> &str {
        &self.manifest.name
    }

    fn version(&self) -> &str {
        &self.manifest.version
    }

    fn kind(&self) -> PluginKind {
        PluginKind::Lua
    }

    fn description(&self) -> Option<&str> {
        self.manifest.description.as_deref()
    }

    fn tools(&self) -> Vec<PluginToolDef> {
        self.tools.clone()
    }

    fn commands(&self) -> Vec<PluginCommandDef> {
        self.commands.clone()
    }

    async fn call_tool(&self, tool_name: &str, input: Value) -> Result<Value, PluginError> {
        let name_owned = tool_name.to_string();
        self.run_blocking(move |lua| {
            let plugin_table: mlua::Table = lua
                .named_registry_value("__pled_plugin")
                .map_err(map_lua_error)?;
            let tools_table: mlua::Table =
                plugin_table
                    .get("tools")
                    .map_err(|_| PluginError::ToolNotFound {
                        name: name_owned.clone(),
                    })?;

            let mut handler = None;
            for tool_tab in tools_table.sequence_values::<mlua::Table>().flatten() {
                let Ok(name) = tool_tab.get::<String>("name") else {
                    continue;
                };
                if name == name_owned {
                    handler = tool_tab.get::<mlua::Function>("handler").ok();
                    break;
                }
            }

            let Some(func) = handler else {
                return Err(PluginError::ToolNotFound { name: name_owned });
            };

            let lua_input = lua.to_value(&input).map_err(map_lua_error)?;
            let result: LuaValue = func.call(lua_input).map_err(map_lua_error)?;
            lua.from_value(result).map_err(map_lua_error)
        })
        .await
    }

    async fn run_command(
        &self,
        cmd_name: &str,
        args: String,
    ) -> Result<CommandOutcome, PluginError> {
        let name_owned = cmd_name.to_string();
        self.run_blocking(move |lua| {
            let plugin_table: mlua::Table = lua
                .named_registry_value("__pled_plugin")
                .map_err(map_lua_error)?;
            let commands_table: mlua::Table =
                plugin_table
                    .get("commands")
                    .map_err(|_| PluginError::CommandNotFound {
                        name: name_owned.clone(),
                    })?;

            let mut handler = None;
            for cmd_tab in commands_table.sequence_values::<mlua::Table>().flatten() {
                let Ok(name) = cmd_tab.get::<String>("name") else {
                    continue;
                };
                if name == name_owned {
                    handler = cmd_tab.get::<mlua::Function>("handler").ok();
                    break;
                }
            }

            let Some(func) = handler else {
                return Err(PluginError::CommandNotFound { name: name_owned });
            };

            let result: LuaValue = func.call(args).map_err(map_lua_error)?;
            parse_lua_command_outcome(lua, result)
        })
        .await
    }

    async fn hook(&self, event: HookEvent) -> Result<HookResult, PluginError> {
        let api_ctx = self.api_ctx.clone();
        self.run_blocking(move |lua| {
            let plugin_table: mlua::Table = lua
                .named_registry_value("__pled_plugin")
                .map_err(map_lua_error)?;
            let Ok(hooks_table) = plugin_table.get::<mlua::Table>("hooks") else {
                return Ok(HookResult::Continue);
            };

            match event {
                HookEvent::PreToolCall {
                    name,
                    input,
                    cwd,
                    paths,
                    globs,
                } => {
                    let Ok(func) = hooks_table.get::<mlua::Function>("pre_tool_call") else {
                        return Ok(HookResult::Continue);
                    };
                    let _cwd_guard = if !cwd.as_os_str().is_empty() {
                        Some(api_ctx.scoped_cwd(cwd.clone()))
                    } else {
                        None
                    };
                    let lua_input = lua.to_value(&input).map_err(map_lua_error)?;
                    // A third argument, `{ paths = {...}, globs = {...}, cwd = "..." }`.
                    let targets = lua
                        .to_value(&serde_json::json!({
                            "paths": paths,
                            "globs": globs,
                            "cwd": cwd.to_string_lossy(),
                        }))
                        .map_err(map_lua_error)?;
                    let result: LuaValue = func
                        .call((name, lua_input, targets))
                        .map_err(map_lua_error)?;
                    parse_lua_hook_result(lua, result)
                }
                HookEvent::PostToolCall {
                    name,
                    input,
                    output,
                } => {
                    let Ok(func) = hooks_table.get::<mlua::Function>("post_tool_call") else {
                        return Ok(HookResult::Continue);
                    };
                    let lua_input = lua.to_value(&input).map_err(map_lua_error)?;
                    let lua_output = lua.to_value(&output).map_err(map_lua_error)?;
                    let result: LuaValue = func
                        .call((name, lua_input, lua_output))
                        .map_err(map_lua_error)?;
                    parse_lua_hook_result(lua, result)
                }
                HookEvent::TurnStart => {
                    let Ok(func) = hooks_table.get::<mlua::Function>("turn_start") else {
                        return Ok(HookResult::Continue);
                    };
                    let result: LuaValue = func.call(()).map_err(map_lua_error)?;
                    parse_lua_hook_result(lua, result)
                }
                HookEvent::TurnEnd {
                    duration_ms,
                    output_tokens,
                } => {
                    let Ok(func) = hooks_table.get::<mlua::Function>("turn_end") else {
                        return Ok(HookResult::Continue);
                    };
                    let stats = lua.create_table().map_err(map_lua_error)?;
                    stats
                        .set("duration_ms", duration_ms)
                        .map_err(map_lua_error)?;
                    stats
                        .set("output_tokens", output_tokens)
                        .map_err(map_lua_error)?;
                    let result: LuaValue = func.call(stats).map_err(map_lua_error)?;
                    parse_lua_hook_result(lua, result)
                }
                HookEvent::OnMessage { role, text } => {
                    let Ok(func) = hooks_table.get::<mlua::Function>("on_message") else {
                        return Ok(HookResult::Continue);
                    };
                    let result: LuaValue = func.call((role, text)).map_err(map_lua_error)?;
                    parse_lua_hook_result(lua, result)
                }
            }
        })
        .await
    }
}

fn parse_lua_command_outcome(lua: &Lua, val: LuaValue) -> Result<CommandOutcome, PluginError> {
    match val {
        LuaValue::Nil => Ok(CommandOutcome::Nothing),
        LuaValue::String(s) => {
            let str_val = s.to_str().map_err(map_lua_error)?;
            if str_val.as_ref() == "nothing" {
                Ok(CommandOutcome::Nothing)
            } else {
                Ok(CommandOutcome::InsertText(str_val.to_string()))
            }
        }
        LuaValue::Table(tab) => {
            if let Ok(text) = tab.get::<String>("insert_text") {
                return Ok(CommandOutcome::InsertText(text));
            }
            if let Ok(prompt) = tab.get::<String>("send_prompt") {
                return Ok(CommandOutcome::SendPrompt(prompt));
            }
            if let Ok(typ) = tab.get::<String>("type") {
                let text = tab.get::<String>("text").unwrap_or_default();
                match typ.as_str() {
                    "insert_text" => return Ok(CommandOutcome::InsertText(text)),
                    "send_prompt" => return Ok(CommandOutcome::SendPrompt(text)),
                    "nothing" => return Ok(CommandOutcome::Nothing),
                    _ => {}
                }
            }
            if tab.contains_key("nothing").unwrap_or(false) {
                return Ok(CommandOutcome::Nothing);
            }
            let json_val: Value = lua
                .from_value(LuaValue::Table(tab))
                .map_err(map_lua_error)?;
            serde_json::from_value(json_val).map_err(|e| PluginError::Serialization(e.to_string()))
        }
        _ => Ok(CommandOutcome::Nothing),
    }
}

fn parse_lua_hook_result(lua: &Lua, val: LuaValue) -> Result<HookResult, PluginError> {
    match val {
        LuaValue::Nil | LuaValue::Boolean(_) => Ok(HookResult::Continue),
        LuaValue::String(s) => {
            let str_val = s.to_str().map_err(map_lua_error)?;
            if str_val.as_ref().eq_ignore_ascii_case("continue") {
                Ok(HookResult::Continue)
            } else {
                Ok(HookResult::Deny {
                    reason: str_val.to_string(),
                })
            }
        }
        LuaValue::Table(tab) => {
            if let Ok(Some(deny_val)) = tab.get::<Option<LuaValue>>("deny") {
                match deny_val {
                    LuaValue::Boolean(false) => {}
                    LuaValue::Boolean(true) => {
                        let reason = tab
                            .get::<String>("reason")
                            .or_else(|_| tab.get::<String>("message"))
                            .unwrap_or_else(|_| "denied".to_string());
                        return Ok(HookResult::Deny { reason });
                    }
                    LuaValue::String(s) => {
                        let reason = s.to_str().map_err(map_lua_error)?.to_string();
                        return Ok(HookResult::Deny { reason });
                    }
                    LuaValue::Table(sub) => {
                        let reason = sub
                            .get::<String>("reason")
                            .or_else(|_| sub.get::<String>("message"))
                            .unwrap_or_else(|_| "denied".to_string());
                        return Ok(HookResult::Deny { reason });
                    }
                    other => {
                        let json_val: Value = lua.from_value(other).map_err(map_lua_error)?;
                        return Ok(HookResult::Deny {
                            reason: json_val.to_string(),
                        });
                    }
                }
            }
            if let Ok(reason) = tab.get::<String>("error") {
                return Ok(HookResult::Deny { reason });
            }
            if let Ok(Some(modify_input)) = tab.get::<Option<LuaValue>>("modify_input") {
                let json_val: Value = lua.from_value(modify_input).map_err(map_lua_error)?;
                return Ok(HookResult::ModifyInput(json_val));
            }
            if let Ok(typ) = tab
                .get::<String>("type")
                .or_else(|_| tab.get::<String>("action"))
            {
                match typ.to_ascii_lowercase().as_str() {
                    "continue" | "allow" => return Ok(HookResult::Continue),
                    "deny" | "block" => {
                        let reason = tab
                            .get::<String>("reason")
                            .or_else(|_| tab.get::<String>("message"))
                            .unwrap_or_else(|_| "denied".to_string());
                        return Ok(HookResult::Deny { reason });
                    }
                    "modify_input" | "modify" => {
                        let input = tab
                            .get::<Option<LuaValue>>("input")
                            .or_else(|_| tab.get::<Option<LuaValue>>("modify_input"))
                            .ok()
                            .flatten()
                            .and_then(|v| lua.from_value(v).ok())
                            .unwrap_or(Value::Null);
                        return Ok(HookResult::ModifyInput(input));
                    }
                    _ => {}
                }
            }
            if let Ok(Some(cont)) = tab.get::<Option<bool>>("continue") {
                return if cont {
                    Ok(HookResult::Continue)
                } else {
                    let reason = tab
                        .get::<String>("reason")
                        .or_else(|_| tab.get::<String>("message"))
                        .unwrap_or_else(|_| "denied".to_string());
                    Ok(HookResult::Deny { reason })
                };
            }
            let json_val: Value = lua
                .from_value(LuaValue::Table(tab))
                .map_err(map_lua_error)?;
            serde_json::from_value(json_val).map_err(|e| PluginError::Serialization(e.to_string()))
        }
        _ => Ok(HookResult::Continue),
    }
}
