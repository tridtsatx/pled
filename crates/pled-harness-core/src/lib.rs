//! Session and agent runtime (spec §6, §8, §10). The daemon owns one [`Core`]; every
//! session, agent, turn, injection, permission and plan lives here. No sockets, no
//! terminal types.
//!
//! Module map:
//! - `core`: [`Core`] — sessions, request routing, task-event routing, idle detection
//! - `session`: [`Session`] — agents, plan, usage, permissions, event sink
//! - `agent`: [`Agent`] — history, status, transcript bookkeeping
//! - `turn`: the turn loop (§6.2) with injection points B/C/D
//! - `inject`: [`InjectionQueue`] and rendering of injections into user messages
//! - `permissions`: the mode × kind × risk matrix, the AllowSession cache, and
//!   the persistent `[permissions]` allow/deny rules and per-project grants
//! - `prompt`: system prompt (static + dynamic), AGENTS.md/CLAUDE.md discovery
//! - `clear`: `/clear` — the conversation reset in place
//! - `compaction`: threshold check and summary turn
//! - `idle_cache`: `[context.idle]` — keep the provider prompt cache warm or compact
//!   before it expires while the main agent is idle (one deadline, only when enabled)
//! - `attached` / `uploads`: files and folders a message attaches (references, not content),
//!   and the host's capped store of files a remote client uploads for that
//! - `transcript`: history → `TranscriptItem`, event sink with seq, delta coalescing
//! - `host`: `ToolHost` implementation handed to tools
//! - `hooks`: user `[hooks]` shell commands on tool/lifecycle events
//! - `naming`: session title generation after the first reply
//! - `ledger`: file ownership between agents sharing one working tree
//! - `fusion`: the two-model turn pipeline — a read-only planner, then an
//!   implementer that works from the plan left in the transcript
//! - `plan_reminder`: a main agent that stops with open plan items is
//!   reminded and its turn goes on, under a per-user-message budget

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub(crate) mod admission_stop;
pub mod agent;
mod attach;
mod attached;
pub mod auth;
pub(crate) mod auto_effort;
mod cache_profile;
pub mod clear;
pub(crate) mod codex_resets;
pub mod compaction;
pub(crate) mod context_breakdown;
pub mod core;
pub(crate) mod economy;
pub mod expand;
pub mod explain;
pub mod fusion;
mod git_mark;
pub mod hooks;
pub mod host;
pub(crate) mod idle_cache;
pub mod inject;
pub(crate) mod latest_write;
pub mod ledger;
pub(crate) mod limits;
mod measurements;
pub mod media;
pub mod naming;
pub mod path_read;
pub mod permissions;
pub mod plan_reminder;
mod profile;
pub mod prompt;
pub mod questions;
pub(crate) mod rpc;
pub mod sampling;
pub mod schedule;
mod secrets;
pub mod session;
mod session_efforts;
mod session_roles;
mod session_usage;
pub(crate) mod state_update;
pub mod style_guard;
pub(crate) mod telemetry;
pub mod tool_inspection;
pub(crate) mod tool_output;
pub mod transcript;
pub(crate) mod transport_mcp;
pub mod turn;
pub mod uploads;
pub mod usage;

pub use core::{Core, CoreDeps, voice};
pub use sampling::CoreSamplingHandler;
pub use session::Session;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("session not found: {0}")]
    SessionNotFound(pled_harness_types::SessionId),
    #[error("agent not found: {0}")]
    AgentNotFound(pled_harness_types::AgentId),
    /// Goes to clients as `Reply::NoModel` on attach.
    #[error("no model configured: set [provider].default or pass --model")]
    NoModel,
    #[error("Fusion: {0:?}")]
    Fusion(pled_harness_types::FusionRefusal),
    #[error("provider: {0}")]
    Provider(#[from] pled_harness_provider::ProviderError),
    #[error("store: {0}")]
    Store(#[from] pled_harness_store::StoreError),
    #[error("exec: {0}")]
    Exec(#[from] pled_harness_exec::ExecError),
    #[error("{0}")]
    Invalid(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

#[cfg(all(test, windows))]
mod test_worker;
