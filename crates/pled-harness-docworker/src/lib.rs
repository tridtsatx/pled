//! The sandboxed document worker of Pled Harness.
//!
//! PDF and Office parsers size buffers from numbers a hostile file controls, and an
//! allocation failure aborts the process, so no document is ever parsed in the daemon.
//! The `pled` binary re-executes itself as the hidden `doc-worker` subcommand and this
//! crate runs both sides of that:
//!
//! - [`run_pdf`] / [`run_office`] / [`run_worker`] (parent, [`run`]): one spawn, limit,
//!   timeout and validation path for every document kind, behind a process-wide gate
//!   of [`limits::MAX_CONCURRENT_WORKERS`] workers.
//! - [`run_stdio_worker`] (child, [`child`]): reads one [`DocRequest`] from stdin, runs the
//!   job and writes one [`DocResponse`] to stdout.
//!
//! Isolation: empty environment plus a short allowlist, wall-clock timeout, OS memory cap
//! (`RLIMIT_AS` on Unix, Job Object on Windows) plus a resident-memory poll (the only cap
//! macOS enforces), `RLIMIT_CPU`, death with the parent (`PR_SET_PDEATHSIG` on Linux, Job
//! Object elsewhere), stdout and request size caps, and re-validation of every response.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

use std::path::PathBuf;
use std::sync::OnceLock;

mod child;
pub mod error;
mod gate;
pub mod limits;
mod memwatch;
mod office_job;
pub mod protocol;
mod run;
mod validate;
mod worker_proc;

#[cfg(unix)]
mod sandbox_unix;
#[cfg(windows)]
mod sandbox_windows;

#[cfg(test)]
mod office_tests;
#[cfg(test)]
mod test_fixtures;
#[cfg(test)]
mod test_worker;

pub use child::run_stdio_worker;
pub use error::DocError;
pub use limits::WorkerLimits;
pub use protocol::{DocJob, DocRequest, DocResponse, OfficeRequest, OfficeResult, TestFault};
pub use run::{run_office, run_pdf, run_worker, run_worker_with_exe};

/// Subcommand name invoked when re-executing the `pled` binary as a document worker.
pub const WORKER_SUBCOMMAND: &str = "doc-worker";

/// Environment variable gate required before a [`TestFault`] is honored inside the worker.
pub(crate) const TEST_HOOK_ENV: &str = "PLED_DOC_TEST_HOOK";

static WORKER_EXE: OnceLock<PathBuf> = OnceLock::new();

/// Register the executable that implements `pled doc-worker`. The first call wins.
/// When unset, [`worker_exe`] falls back to `std::env::current_exe()`.
pub fn set_worker_exe(exe: PathBuf) {
    let _ = WORKER_EXE.set(exe);
}

/// Resolve the worker executable path.
pub fn worker_exe() -> Result<PathBuf, DocError> {
    if let Some(exe) = WORKER_EXE.get() {
        return Ok(exe.clone());
    }
    Ok(std::env::current_exe()?)
}
