//! Plugin execution runtime and host for Pled Harness.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod error;
pub mod host;
pub mod lua;
pub mod lua_api;
mod lua_fs;
mod lua_redact;
mod lua_sandbox;
pub mod marketplace;
pub mod runtime;
pub mod sink;
pub mod targets;
pub mod types;
pub mod validate;
mod validate_lua;
pub mod wasm;

pub use error::PluginError;
pub use host::PluginHost;
pub use lua::LuaPlugin;
pub use lua_api::{
    DEFAULT_EXEC_TIMEOUT, LuaApiContext, MAX_EXEC_OUTPUT_BYTES, MAX_GLOB_RESULTS, MAX_JSON_BYTES,
    MAX_READ_FILE_BYTES, MAX_RECORDED_EFFECTS, PluginEffect, PluginLogLevel,
};
pub use runtime::PluginRuntime;
pub use sink::{NoopUiSink, UiSink};
pub use targets::{CallTargets, call_targets};
pub use types::{
    CommandOutcome, HookEvent, HookResult, PluginCommandDef, PluginInfo, PluginKind,
    PluginManifest, PluginPermissions, PluginToolDef,
};
pub use validate::{
    MAX_LUA_FILES, MAX_LUA_SCRIPT_BYTES, MAX_MANIFEST_BYTES, MAX_PLUGIN_DIR_BYTES,
    MAX_PLUGIN_FILE_COUNT, PluginValidationReport, ValidationIssue, ValidationSeverity,
    validate_plugin_dir,
};
pub use wasm::WasmPlugin;
