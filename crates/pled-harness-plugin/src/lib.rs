//! Plugin execution runtime and host for Pled Harness.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod error;
pub mod host;
pub mod lua;
pub mod marketplace;
pub mod runtime;
pub mod sink;
pub mod targets;
pub mod types;
pub mod wasm;

pub use error::PluginError;
pub use host::PluginHost;
pub use lua::LuaPlugin;
pub use runtime::PluginRuntime;
pub use sink::{NoopUiSink, UiSink};
pub use targets::{CallTargets, call_targets};
pub use types::{
    CommandOutcome, HookEvent, HookResult, PluginCommandDef, PluginInfo, PluginKind,
    PluginManifest, PluginToolDef,
};
pub use wasm::WasmPlugin;
