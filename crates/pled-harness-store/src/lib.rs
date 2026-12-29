//! SQLite persistence (rusqlite, bundled, WAL). One writer thread owned by the daemon;
//! all access goes through [`Store`], whose methods are async wrappers over a command
//! channel to that thread, so callers never block the tokio runtime.
//!
//! Schema (spec §12): sessions, messages, agents, tasks, plans, usage, compaction,
//! messages_fts (FTS5). Migrations live in `schema.rs` and run on open.
//!
//! Submodules (to implement): `schema`, `worker`, `queries`, plus the `Store` facade here.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod cache_evidence;
pub mod capabilities;
pub mod economy;
pub mod measurements;
pub mod queries;
pub mod schema;
pub mod throughput;
pub mod worker;

mod batch;
mod reader;
mod txn;

pub use queries::{
    AdmissionCursor, AgentRestore, CompactionRecord, ExternalSessionRef, LocalProviderRollup,
    LocalUsageBreakdown, MessageAdmission, MessageAdmissionPage, MessageAdmissionResult,
    MessageAdmissionState, MessagePage, MessageRow, PinOutcome, RouteUsageBucket, SearchHit,
    SessionCursor, SessionFilter, SessionPage, SessionUnbilledRoute, SpawnHistory, TaskAdmission,
    TaskAdmissionResult, ToolInspectionRecord,
};
pub use worker::{Store, backup_sqlite_to};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("store worker stopped")]
    Closed,
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid store data: {0}")]
    Invalid(String),
    /// A budgeted read (the session search) was interrupted at its deadline.
    #[error("the read ran out of its time budget")]
    OutOfTime,
    /// The blocking task a read ran on panicked or was cancelled.
    #[error("store read task failed: {0}")]
    ReadTask(String),
}
