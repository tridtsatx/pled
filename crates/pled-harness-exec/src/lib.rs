//! Background task manager. Every shell command in Pled Harness is a task: spawned with
//! pipes in its own process group, output spooled to a file, a bounded head/tail
//! buffer kept in RAM, progress parsed from output or reported by the agent, and a
//! stall watchdog. Foreground vs background is only a matter of who waits. A
//! kill reaches the task's whole process tree ([`tree`]).
//!
//! Every task is also capped in memory, so a model cannot launch a script that
//! allocates the whole machine and takes the desktop down with an OOM kill.
//! See [`memcap`] for the arithmetic, [`memlimit`] for the runtime and the
//! raise flow, [`memcgroup`] / [`memrlimit`] for the two Unix enforcement
//! mechanisms (Windows: the task's Job Object, `job.rs`), and [`memsessions`]
//! for the live-session division.
//!
//! Public surface (implemented in the submodules):
//! - [`TaskManager`]: spawn / info / list / wait / kill / tail / report_progress / subscribe / shutdown
//! - [`TaskSpec`], [`TaskEvent`], [`WaitResult`]
//! - [`HeadTailBuffer`]: bounded output buffer (port of codex `head_tail_buffer`)
//! - [`progress`]: output parsers (cargo, jest/npm, pytest, generic `n/m` and `n%`)
//! - [`Redactor`]: the daemon's known secrets, cut out of all output by exact value
//! - [`MemoryLimiter`]: tool memory ceiling, live-session split, raise routing
//! - [`ResourceGuard`]: keeps machine memory and spool disk free (refuses spawns,
//!   softly stops the largest tree on a sustained breach)

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

mod activity;
mod admission;
pub mod buffer;
pub mod git_hooks;
#[cfg(windows)]
pub mod job;
mod lines;
pub mod manager;
pub mod memcap;
pub mod memcgroup;
pub mod memlimit;
pub mod memrlimit;
pub mod memsessions;
pub mod oneshot;
pub mod progress;
pub mod redact;
pub mod resources;
pub mod shell;
pub mod spec;
mod spool;
mod state;
mod supervisor;
mod transfer;
mod tree;

pub use buffer::HeadTailBuffer;
pub use manager::{
    ExecError, ForegroundGuard, OutputWindow, TaskEvent, TaskManager, WaitResult, resolve_pled_exe,
};
pub use memcap::{LimitKind, MemoryCeiling, MemoryPolicy};
pub use memlimit::{
    DeniedBy, LimitBackend, MemoryLimiter, RaiseGate, RaiseOutcome, RaiseRequest, RaiseTarget,
    RaiseVerdict, SpawnPlan, SpawnSetup,
};
pub use memsessions::{SessionLease, SessionRegistry};
pub use oneshot::{CapturedOutput, run_capture, run_capture_without_env};
pub use redact::{Redactor, SecretSet, StreamRedactor};
pub use resources::{NoticeLevel, ResourceGuard, ResourceNotice};
pub use spec::TaskSpec;
