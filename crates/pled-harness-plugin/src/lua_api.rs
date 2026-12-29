//! The `pled` global Lua API, permission gates, and recorded UI effects.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mlua::{Lua, LuaSerdeExt, MultiValue, Value as LuaValue};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::PluginError;
use crate::lua_fs::{glob_bounded, resolve_bounded_file, run_bounded_exec};
use crate::lua_redact::{redact_config_value, redact_secret_text, truncate_utf8};
use crate::sink::UiSink;
use crate::types::PluginPermissions;

pub(crate) const PERMISSION_DENIED_SENTINEL: &str = "__PLED_PERMISSION_DENIED__:";

/// Maximum UI/diagnostic effects retained per plugin instance before dropping oldest.
pub const MAX_RECORDED_EFFECTS: usize = 256;
/// Default maximum bytes read by `pled.read_file`.
pub const MAX_READ_FILE_BYTES: usize = 256 * 1024;
/// Default maximum paths returned by `pled.glob`.
pub const MAX_GLOB_RESULTS: usize = 512;
/// Default maximum stdout/stderr bytes captured per stream by `pled.exec`.
pub const MAX_EXEC_OUTPUT_BYTES: usize = 64 * 1024;
/// Default wall-clock timeout for `pled.exec`.
pub const DEFAULT_EXEC_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum serialized JSON payload bytes accepted or produced by `pled.json`.
pub const MAX_JSON_BYTES: usize = 1024 * 1024;
/// Maximum byte length of a single toast, status, or log message.
const MAX_EFFECT_TEXT_BYTES: usize = 4 * 1024;

/// Log level emitted via `pled.log`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginLogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl PluginLogLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "debug" | "trace" => Self::Debug,
            "warn" | "warning" => Self::Warn,
            "error" | "err" => Self::Error,
            _ => Self::Info,
        }
    }
}

/// UI or diagnostic effect recorded by a Lua plugin call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PluginEffect {
    Toast(String),
    Status(String),
    Log {
        level: PluginLogLevel,
        message: String,
    },
}

/// Host capabilities, configuration view, and effect recorder exposed via `pled`.
#[derive(Clone)]
pub struct LuaApiContext {
    pub permissions: PluginPermissions,
    cwd: Arc<Mutex<PathBuf>>,
    config: Arc<BTreeMap<String, Value>>,
    ui_sink: Arc<dyn UiSink>,
    effects: Arc<Mutex<Vec<PluginEffect>>>,
    exec_timeout: Duration,
    max_read_bytes: usize,
    max_glob_results: usize,
    max_exec_output_bytes: usize,
}

impl LuaApiContext {
    pub fn new(permissions: PluginPermissions, cwd: PathBuf, ui_sink: Arc<dyn UiSink>) -> Self {
        Self {
            permissions,
            cwd: Arc::new(Mutex::new(cwd)),
            config: Arc::new(BTreeMap::new()),
            ui_sink,
            effects: Arc::new(Mutex::new(Vec::new())),
            exec_timeout: DEFAULT_EXEC_TIMEOUT,
            max_read_bytes: MAX_READ_FILE_BYTES,
            max_glob_results: MAX_GLOB_RESULTS,
            max_exec_output_bytes: MAX_EXEC_OUTPUT_BYTES,
        }
    }

    /// Attaches a read-only plugin configuration map (redacted on access).
    pub fn with_config(mut self, config: BTreeMap<String, Value>) -> Self {
        self.config = Arc::new(config);
        self
    }

    /// Overrides the timeout applied to `pled.exec`.
    pub fn with_exec_timeout(mut self, timeout: Duration) -> Self {
        self.exec_timeout = timeout;
        self
    }

    /// Overrides the per-file byte limit applied to `pled.read_file`.
    pub fn with_max_read_bytes(mut self, max_bytes: usize) -> Self {
        self.max_read_bytes = max_bytes;
        self
    }

    /// Overrides the per-stream output byte limit applied to `pled.exec`.
    pub fn with_max_exec_output_bytes(mut self, max_bytes: usize) -> Self {
        self.max_exec_output_bytes = max_bytes;
        self
    }

    /// Returns the active working directory seen by `pled.cwd()`.
    pub fn current_cwd(&self) -> PathBuf {
        self.cwd.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Temporarily overrides `cwd` for the lifetime of the returned guard.
    pub(crate) fn scoped_cwd(&self, next: PathBuf) -> CwdGuard {
        let prev = match self.cwd.lock() {
            Ok(mut guard) => {
                let old = guard.clone();
                *guard = next;
                Some(old)
            }
            Err(_) => None,
        };
        CwdGuard {
            cwd: self.cwd.clone(),
            prev,
        }
    }

    /// Drains all recorded effects since the previous drain.
    pub fn drain_effects(&self) -> Vec<PluginEffect> {
        self.effects
            .lock()
            .map(|mut buf| std::mem::take(&mut *buf))
            .unwrap_or_default()
    }

    /// Returns a snapshot of currently recorded effects without clearing them.
    pub fn effects(&self) -> Vec<PluginEffect> {
        self.effects
            .lock()
            .map(|buf| buf.clone())
            .unwrap_or_default()
    }

    fn record_effect(&self, effect: PluginEffect) {
        if let Ok(mut buf) = self.effects.lock() {
            if buf.len() >= MAX_RECORDED_EFFECTS {
                buf.remove(0);
            }
            buf.push(effect);
        }
    }
}

pub(crate) struct CwdGuard {
    cwd: Arc<Mutex<PathBuf>>,
    prev: Option<PathBuf>,
}

impl Drop for CwdGuard {
    fn drop(&mut self) {
        if let Some(prev) = self.prev.take()
            && let Ok(mut guard) = self.cwd.lock()
        {
            *guard = prev;
        }
    }
}

fn permission_denied(detail: &str) -> mlua::Error {
    mlua::Error::runtime(format!("{PERMISSION_DENIED_SENTINEL}{detail}"))
}

fn config_key_allowed(allowed: &[String], key: &str) -> bool {
    if allowed.is_empty() {
        return true;
    }
    allowed.iter().any(|prefix| {
        key == prefix
            || key
                .strip_prefix(prefix.as_str())
                .is_some_and(|rest| rest.starts_with('.'))
    })
}

fn lookup_config_value(config: &BTreeMap<String, Value>, key: &str) -> Option<(String, Value)> {
    let mut parts = key.split('.');
    let first = parts.next()?;
    let mut current = config.get(first)?;
    let mut leaf_key = first.to_string();
    for seg in parts {
        let map = current.as_object()?;
        current = map.get(seg)?;
        leaf_key = seg.to_string();
    }
    Some((leaf_key, current.clone()))
}

fn install_ui_and_log(lua: &Lua, pled: &mlua::Table, ctx: &LuaApiContext) -> mlua::Result<()> {
    let ctx_toast = ctx.clone();
    pled.set(
        "toast",
        lua.create_function(move |_, text: String| {
            let safe = truncate_utf8(&text, MAX_EFFECT_TEXT_BYTES);
            ctx_toast.ui_sink.toast(&safe);
            ctx_toast.record_effect(PluginEffect::Toast(safe));
            Ok(())
        })?,
    )?;

    let ctx_status = ctx.clone();
    pled.set(
        "status",
        lua.create_function(move |_, text: String| {
            let safe = truncate_utf8(&text, MAX_EFFECT_TEXT_BYTES);
            ctx_status.ui_sink.status(&safe);
            ctx_status.record_effect(PluginEffect::Status(safe));
            Ok(())
        })?,
    )?;

    let ctx_log = ctx.clone();
    pled.set(
        "log",
        lua.create_function(move |lua, args: MultiValue| {
            let mut iter = args.into_iter();
            let first = iter.next();
            let second = iter.next();
            let (level, raw_msg) = match (first, second) {
                (Some(LuaValue::String(lvl)), Some(LuaValue::String(msg))) => (
                    PluginLogLevel::parse(&lvl.to_str()?),
                    msg.to_str()?.to_string(),
                ),
                (Some(LuaValue::String(msg)), None) => {
                    (PluginLogLevel::Info, msg.to_str()?.to_string())
                }
                (Some(val), None) => (PluginLogLevel::Info, lua_value_to_string(lua, &val)),
                (Some(lvl), Some(val)) => (
                    PluginLogLevel::parse(&lua_value_to_string(lua, &lvl)),
                    lua_value_to_string(lua, &val),
                ),
                (None, _) => (PluginLogLevel::Info, String::new()),
            };
            let redacted = truncate_utf8(&redact_secret_text(&raw_msg), MAX_EFFECT_TEXT_BYTES);
            match level {
                PluginLogLevel::Debug => log::debug!("plugin: {redacted}"),
                PluginLogLevel::Info => log::info!("plugin: {redacted}"),
                PluginLogLevel::Warn => log::warn!("plugin: {redacted}"),
                PluginLogLevel::Error => log::error!("plugin: {redacted}"),
            }
            ctx_log.ui_sink.log(level.as_str(), &redacted);
            ctx_log.record_effect(PluginEffect::Log {
                level,
                message: redacted,
            });
            Ok(())
        })?,
    )?;

    let ctx_cwd = ctx.clone();
    pled.set(
        "cwd",
        lua.create_function(move |_, ()| Ok(ctx_cwd.current_cwd().to_string_lossy().into_owned()))?,
    )?;

    Ok(())
}

fn lua_value_to_string(lua: &Lua, val: &LuaValue) -> String {
    match val {
        LuaValue::Nil => "nil".to_string(),
        LuaValue::Boolean(b) => b.to_string(),
        LuaValue::Integer(i) => i.to_string(),
        LuaValue::Number(n) => n.to_string(),
        LuaValue::String(s) => s.to_str().map(|v| v.to_string()).unwrap_or_default(),
        LuaValue::Table(_) => lua
            .from_value::<Value>(val.clone())
            .ok()
            .map(|v| redact_config_value("", &v).to_string())
            .unwrap_or_else(|| "<table>".to_string()),
        _ => format!("{val:?}"),
    }
}

fn install_json(lua: &Lua, pled: &mlua::Table) -> mlua::Result<()> {
    let json_table = lua.create_table()?;
    json_table.set(
        "encode",
        lua.create_function(|lua, value: LuaValue| {
            let json_val: Value = lua.from_value(value)?;
            let encoded = serde_json::to_string(&json_val)
                .map_err(|e| mlua::Error::runtime(format!("json encode failed: {e}")))?;
            if encoded.len() > MAX_JSON_BYTES {
                return Err(mlua::Error::runtime(format!(
                    "json payload exceeds maximum size of {MAX_JSON_BYTES} bytes"
                )));
            }
            Ok(encoded)
        })?,
    )?;
    json_table.set(
        "decode",
        lua.create_function(|lua, raw: String| {
            if raw.len() > MAX_JSON_BYTES {
                return Err(mlua::Error::runtime(format!(
                    "json payload exceeds maximum size of {MAX_JSON_BYTES} bytes"
                )));
            }
            let json_val: Value = serde_json::from_str(&raw)
                .map_err(|e| mlua::Error::runtime(format!("json decode failed: {e}")))?;
            lua.to_value(&json_val)
        })?,
    )?;
    pled.set("json", json_table)?;
    Ok(())
}

fn install_fs_config_exec(lua: &Lua, pled: &mlua::Table, ctx: &LuaApiContext) -> mlua::Result<()> {
    let ctx_read = ctx.clone();
    pled.set(
        "read_file",
        lua.create_function(move |_, path: String| {
            if !ctx_read.permissions.read_file {
                return Err(permission_denied("read_file permission is not granted"));
            }
            let cwd = ctx_read.current_cwd();
            let resolved = resolve_bounded_file(&cwd, &ctx_read.permissions.allowed_paths, &path)
                .map_err(mlua::Error::runtime)?;
            read_file_bounded(&resolved, ctx_read.max_read_bytes)
        })?,
    )?;

    let ctx_glob = ctx.clone();
    pled.set(
        "glob",
        lua.create_function(move |lua, pattern: String| {
            if !ctx_glob.permissions.glob {
                return Err(permission_denied("glob permission is not granted"));
            }
            let cwd = ctx_glob.current_cwd();
            let matches = glob_bounded(
                &cwd,
                &ctx_glob.permissions.allowed_paths,
                &pattern,
                ctx_glob.max_glob_results,
            )
            .map_err(mlua::Error::runtime)?;
            let table = lua.create_table_with_capacity(matches.len(), 0)?;
            for (idx, path) in matches.into_iter().enumerate() {
                table.set(idx + 1, path)?;
            }
            Ok(table)
        })?,
    )?;

    let ctx_cfg = ctx.clone();
    pled.set(
        "config",
        lua.create_function(move |lua, key: Option<String>| {
            if !ctx_cfg.permissions.config {
                return Err(permission_denied("config permission is not granted"));
            }
            match key {
                None => {
                    let mut map = serde_json::Map::new();
                    for (k, v) in ctx_cfg.config.iter() {
                        if config_key_allowed(&ctx_cfg.permissions.allowed_config_keys, k) {
                            map.insert(k.clone(), redact_config_value(k, v));
                        }
                    }
                    lua.to_value(&Value::Object(map))
                }
                Some(k) => {
                    if !config_key_allowed(&ctx_cfg.permissions.allowed_config_keys, &k) {
                        return Err(permission_denied(&format!(
                            "config key '{k}' is not in allowed_config_keys"
                        )));
                    }
                    match lookup_config_value(&ctx_cfg.config, &k) {
                        Some((leaf, val)) => lua.to_value(&redact_config_value(&leaf, &val)),
                        None => Ok(LuaValue::Nil),
                    }
                }
            }
        })?,
    )?;

    let ctx_exec = ctx.clone();
    pled.set(
        "exec",
        lua.create_function(move |lua, (cmd, args): (String, Option<Vec<String>>)| {
            if !ctx_exec.permissions.exec {
                return Err(permission_denied("exec permission is not granted"));
            }
            let cwd = ctx_exec.current_cwd();
            let arg_list = args.unwrap_or_default();
            let out = run_bounded_exec(
                &cwd,
                &ctx_exec.permissions,
                &cmd,
                &arg_list,
                ctx_exec.exec_timeout,
                ctx_exec.max_exec_output_bytes,
            )
            .map_err(|msg| {
                if msg.contains("not in allowed_commands") {
                    permission_denied(&msg)
                } else {
                    mlua::Error::runtime(msg)
                }
            })?;
            let table = lua.create_table()?;
            match out.code {
                Some(code) => table.set("code", code)?,
                None => table.set("code", LuaValue::Nil)?,
            }
            table.set("ok", out.ok)?;
            table.set("stdout", out.stdout)?;
            table.set("stderr", out.stderr)?;
            table.set("truncated", out.truncated)?;
            Ok(table)
        })?,
    )?;

    Ok(())
}

fn read_file_bounded(path: &Path, max_bytes: usize) -> mlua::Result<String> {
    let file = std::fs::File::open(path)
        .map_err(|e| mlua::Error::runtime(format!("failed to open file: {e}")))?;
    let meta = file
        .metadata()
        .map_err(|e| mlua::Error::runtime(format!("failed to stat file: {e}")))?;
    if !meta.is_file() {
        return Err(mlua::Error::runtime("path is not a regular file"));
    }
    let mut buf = Vec::new();
    let limit = (max_bytes as u64).saturating_add(1);
    file.take(limit)
        .read_to_end(&mut buf)
        .map_err(|e| mlua::Error::runtime(format!("failed to read file: {e}")))?;
    if buf.len() > max_bytes {
        return Err(mlua::Error::runtime(format!(
            "file exceeds maximum allowed size of {max_bytes} bytes"
        )));
    }
    String::from_utf8(buf)
        .map_err(|e| mlua::Error::runtime(format!("file is not valid UTF-8: {e}")))
}

/// Installs the `pled` global API table into `lua`.
pub(crate) fn install_pled_api(lua: &Lua, ctx: &LuaApiContext) -> Result<(), PluginError> {
    let pled = lua
        .create_table()
        .map_err(|e| PluginError::Lua(e.to_string()))?;
    install_ui_and_log(lua, &pled, ctx).map_err(|e| PluginError::Lua(e.to_string()))?;
    install_json(lua, &pled).map_err(|e| PluginError::Lua(e.to_string()))?;
    install_fs_config_exec(lua, &pled, ctx).map_err(|e| PluginError::Lua(e.to_string()))?;
    lua.globals()
        .set("pled", pled)
        .map_err(|e| PluginError::Lua(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
#[path = "lua_api_tests.rs"]
mod lua_api_tests;
