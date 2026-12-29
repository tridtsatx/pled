//! Lua 5.4 sandbox construction, deadline hook enforcement, and error mapping.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use mlua::{HookTriggers, Lua, LuaOptions, StdLib, Value as LuaValue, VmState};

use crate::error::PluginError;
use crate::lua_api::PERMISSION_DENIED_SENTINEL;

pub(crate) const TIMEOUT_SENTINEL: &str = "__PLED_TIMEOUT__";
const HOOK_INSTRUCTION_STEP: u32 = 1000;

/// Globals explicitly cleared from the Lua environment after creating the VM.
const UNSAFE_GLOBALS: &[&str] = &[
    "dofile",
    "loadfile",
    "load",
    "require",
    "io",
    "os",
    "package",
    "debug",
    "collectgarbage",
    "module",
    "getfenv",
    "setfenv",
    "loadstring",
];

/// Creates a tightened Lua 5.4 VM restricted to pure safe stdlibs with unsafe globals removed.
pub(crate) fn create_sandboxed_lua() -> Result<Lua, PluginError> {
    let libs = StdLib::COROUTINE | StdLib::TABLE | StdLib::STRING | StdLib::UTF8 | StdLib::MATH;
    let lua = Lua::new_with(libs, LuaOptions::default()).map_err(map_lua_error)?;
    let globals = lua.globals();
    for name in UNSAFE_GLOBALS {
        globals.set(*name, LuaValue::Nil).map_err(map_lua_error)?;
    }
    if let Ok(string_lib) = globals.get::<mlua::Table>("string") {
        string_lib
            .set("dump", LuaValue::Nil)
            .map_err(map_lua_error)?;
    }
    Ok(lua)
}

/// Runs `f` with an instruction-count deadline hook so infinite loops abort cleanly.
pub(crate) fn run_with_lua_timeout<F, R>(
    lua: &Lua,
    timeout: Duration,
    f: F,
) -> Result<R, PluginError>
where
    F: FnOnce(&Lua) -> Result<R, PluginError>,
{
    let deadline = Instant::now() + timeout;
    let timed_out = Arc::new(AtomicBool::new(false));
    let timed_out_hook = timed_out.clone();

    lua.set_hook(
        HookTriggers::default().every_nth_instruction(HOOK_INSTRUCTION_STEP),
        move |_lua, _debug| {
            if timed_out_hook.load(Ordering::Relaxed) || Instant::now() >= deadline {
                timed_out_hook.store(true, Ordering::Release);
                Err(mlua::Error::runtime(TIMEOUT_SENTINEL))
            } else {
                Ok(VmState::Continue)
            }
        },
    )
    .map_err(map_lua_error)?;

    let result = f(lua);
    lua.remove_hook();

    if timed_out.load(Ordering::Acquire) {
        return Err(PluginError::Timeout);
    }
    result
}

pub(crate) fn map_lua_error(err: mlua::Error) -> PluginError {
    match &err {
        mlua::Error::MemoryError(_) => PluginError::MemoryLimit(err.to_string()),
        mlua::Error::RuntimeError(msg) if msg.contains(TIMEOUT_SENTINEL) => PluginError::Timeout,
        mlua::Error::RuntimeError(msg) => {
            if let Some((_, detail)) = msg.split_once(PERMISSION_DENIED_SENTINEL) {
                let first_line = detail.lines().next().unwrap_or(detail).trim();
                PluginError::PermissionDenied(first_line.to_string())
            } else {
                PluginError::Lua(msg.clone())
            }
        }
        _ => {
            let msg = err.to_string();
            if msg.contains("not enough memory") || msg.contains("memory limit") {
                PluginError::MemoryLimit(msg)
            } else if msg.contains(TIMEOUT_SENTINEL) {
                PluginError::Timeout
            } else if let Some((_, detail)) = msg.split_once(PERMISSION_DENIED_SENTINEL) {
                let first_line = detail.lines().next().unwrap_or(detail).trim();
                PluginError::PermissionDenied(first_line.to_string())
            } else {
                PluginError::Lua(msg)
            }
        }
    }
}
