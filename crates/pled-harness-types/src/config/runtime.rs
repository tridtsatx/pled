//! Daemon, agent and command execution limits and permissions.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::model::Effort;
use crate::state::Mode;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExecConfig {
    /// Foreground wait before a command is handed to the background.
    pub yield_after_secs: u64,
    /// Silence before a stall notification.
    pub stall_secs: u64,
    pub max_spool_bytes: u64,
    /// In-RAM tail per task.
    pub tail_bytes: usize,
    pub kill_grace_secs: u64,
    /// Simultaneous processes one session may run. Unlike the per-agent tool
    /// worker cap this is a real OS budget — every task holds a live process
    /// group, three descriptors and ~80 KiB of RAM — so it is a ceiling on
    /// concurrency, not a queue length. It does bind a fleet: 128 subagents that
    /// all reach for `bash` at once will hit it, and the rest get
    /// `TooManyTasks` rather than waiting. Raise it for such a session.
    pub max_tasks: usize,
    /// Hard cap for a foreground command without `background`.
    pub default_timeout_secs: u64,
    /// `bash` runs a lone `cat FILE` as `read` and points a lone `grep`/`find`… at the
    /// tool that does it better (pipes, chains and redirects run as written).
    pub intercept_commands: bool,
    /// Commands the model runs drop `Co-Authored-By:` trailers from the commit
    /// messages `git commit` and `git merge` write (a config-based `commit-msg`
    /// hook injected through the process environment; git 2.54+).
    pub strip_co_authored_by: bool,
}

impl Default for ExecConfig {
    fn default() -> Self {
        Self {
            yield_after_secs: 5,
            stall_secs: 120,
            max_spool_bytes: 50 * 1024 * 1024,
            tail_bytes: 64 * 1024,
            kill_grace_secs: 5,
            max_tasks: 64,
            default_timeout_secs: 3600,
            intercept_commands: true,
            strip_co_authored_by: true,
        }
    }
}

/// `[resources]`: machine-resource guard for supervised processes. Soft limits:
/// a breach must persist for `grace_secs` before anything is stopped, and a stop is
/// SIGTERM first, SIGKILL only after `term_wait_secs`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResourcesConfig {
    pub enabled: bool,
    /// Share of total memory (or of the cgroup limit when lower) that must stay free; 0 = off.
    pub min_free_percent: u8,
    /// Extra MB below the reserve tolerated before it counts as a breach.
    pub overshoot_mb: u64,
    /// A breach must persist this long before a process tree is stopped.
    pub grace_secs: u64,
    /// SIGTERM, wait this long, then SIGKILL.
    pub term_wait_secs: u64,
    /// Hard cap for one process tree as % of total memory; 0 = off.
    pub max_process_percent: u8,
    /// Niceness for spawned processes; 0 = off.
    pub nice: i32,
    /// Free MB required on the output spool directory.
    pub min_free_disk_mb: u64,
    /// Share of total spool disk space that must stay free; 0 = off.
    pub min_free_disk_percent: u8,
    /// Sampling interval in ms while memory is comfortably above the reserve.
    pub sample_ms_idle_headroom: u64,
    /// Sampling interval in ms near or below the reserve.
    pub sample_ms_pressure: u64,
}

impl Default for ResourcesConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            min_free_percent: 20,
            overshoot_mb: 512,
            grace_secs: 10,
            term_wait_secs: 5,
            max_process_percent: 0,
            nice: 10,
            min_free_disk_mb: 512,
            min_free_disk_percent: 0,
            sample_ms_idle_headroom: 1000,
            sample_ms_pressure: 200,
        }
    }
}

/// Default and hard ceiling for `limits.max_provider_concurrency`. The values
/// mirror the provider runtime's own governor (`DEFAULT_PROVIDER_CONCURRENCY`
/// / `MAX_PROVIDER_CONCURRENCY`), which rejects anything outside them — the
/// daemon hands the config value to `set_provider_concurrency_ceiling` and
/// keeps the runtime's answer.
pub const DEFAULT_PROVIDER_CONCURRENCY: u32 = 128;
pub const MAX_PROVIDER_CONCURRENCY: u32 = 1024;

/// `[limits]`: the ceilings the runtime really enforces. Every field here is
/// applied by `pled-harness-daemon`'s wiring at startup; a limit nothing reads would
/// be a lie, so there are none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LimitsConfig {
    /// In-flight provider requests allowed per (base url, credential)
    /// governor; the daemon sets it as the runtime ceiling.
    pub max_provider_concurrency: u32,
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            max_provider_concurrency: DEFAULT_PROVIDER_CONCURRENCY,
        }
    }
}

pub const DEFAULT_MAX_LIVE_AGENTS: usize = 16;
pub const DEFAULT_MAX_AGENT_TURNS: u32 = 200;
pub const DEFAULT_RESTRICTED_SUBAGENT_MODELS: &[&str] = &["fable", "astra"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentsConfig {
    /// Most subagents alive at once in one session; a spawn past it is refused.
    pub max_live: usize,
    #[serde(skip)]
    pub default_model: Option<String>,
    #[serde(skip)]
    pub default_effort: Option<Effort>,
    /// Max tool-calling turns for one subagent before it is stopped: the stop
    /// for a subagent caught in a loop.
    pub max_turns: u32,
    /// Allow models matching `restricted_models` to be spawned as subagents.
    pub allow_restricted: bool,
    /// Case-insensitive model id substrings refused for subagents unless
    /// `allow_restricted` is enabled.
    pub restricted_models: Vec<String>,
}

impl Default for AgentsConfig {
    fn default() -> Self {
        Self {
            max_live: DEFAULT_MAX_LIVE_AGENTS,
            default_model: None,
            default_effort: None,
            max_turns: DEFAULT_MAX_AGENT_TURNS,
            allow_restricted: false,
            restricted_models: DEFAULT_RESTRICTED_SUBAGENT_MODELS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DaemonConfig {
    pub idle_timeout_secs: u64,
    pub socket: Option<PathBuf>,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            idle_timeout_secs: 600,
            socket: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PermissionsConfig {
    pub default_mode: Mode,
    pub allow_catastrophic: bool,
    /// `provider/model` for permission explanations (the `e` key on a pending
    /// permission); default: the session's own model.
    pub explain_model: Option<String>,
    /// Rules that answer a prompt with "allow": `tool` or `tool:pattern`, e.g.
    /// `"bash:cargo clean *"`, `"edit:src/**"`, `"github__get_pr"`. They only
    /// lift an Ask (never Plan-mode denials or catastrophic commands) and only
    /// for calls rated at most `Low` risk; an unrated tool (MCP, plugin) is
    /// allowed by naming it. Syntax: `pled_harness_core::permissions::rules`.
    pub allow: Vec<String>,
    /// Rules that deny a call in every mode; deny wins over every allow. They
    /// see only calls that ask for permission.
    pub deny: Vec<String>,
}

impl Default for PermissionsConfig {
    fn default() -> Self {
        Self {
            default_mode: Mode::Build,
            allow_catastrophic: false,
            explain_model: None,
            allow: Vec::new(),
            deny: Vec::new(),
        }
    }
}
