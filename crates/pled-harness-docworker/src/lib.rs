//! Parent-side supervisor for the sandboxed `pled-doc-worker` executable.
//!
//! PDF and Office parsers size buffers from numbers a hostile file controls, and an
//! allocation failure aborts the process, so no document is ever parsed in the daemon
//! or GUI process. This crate spawns the standalone `pled-doc-worker` binary under strict
//! environment, timeout, memory, and stdout caps.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

use std::path::PathBuf;
use std::sync::OnceLock;

pub mod error;
mod gate;
pub mod limits;
mod memwatch;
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

pub use error::DocError;
pub use limits::WorkerLimits;
pub use protocol::{
    DocJob, DocRequest, DocResponse, OfficeBuildRequest, OfficeBuildResult, OfficeCheckRequest,
    OfficeCheckResult, OfficeRequest, OfficeResult, TestFault,
};
pub use run::{
    run_office, run_office_build, run_office_check, run_pdf, run_worker, run_worker_with_exe,
};

/// Subcommand name accepted by `pled doc-worker` (delegated to `pled-doc-worker`).
pub const WORKER_SUBCOMMAND: &str = "doc-worker";

/// Name of the standalone document worker executable.
pub const WORKER_BIN_NAME: &str = if cfg!(windows) {
    "pled-doc-worker.exe"
} else {
    "pled-doc-worker"
};

/// Environment variable gate required before a [`TestFault`] is honored inside the worker.
pub const TEST_HOOK_ENV: &str = "PLED_DOC_TEST_HOOK";

static WORKER_EXE: OnceLock<PathBuf> = OnceLock::new();

/// Explicitly register the `pled-doc-worker` executable. The first call wins.
pub fn set_worker_exe(exe: PathBuf) {
    let _ = WORKER_EXE.set(exe);
}

/// Resolve the `pled-doc-worker` executable:
/// 1. Explicit [`set_worker_exe`] registration.
/// 2. `PLED_DOC_WORKER` environment variable.
/// 3. Sibling of `current_exe()` (`<dir>/pled-doc-worker[.exe]`).
/// 4. Parent of sibling dir (`<dir>/../pled-doc-worker[.exe]`) for `target/*/deps/<test>`.
/// 5. `"pled-doc-worker"` on `PATH`.
pub fn worker_exe() -> Result<PathBuf, DocError> {
    if let Some(exe) = WORKER_EXE.get() {
        return Ok(exe.clone());
    }
    if let Some(env_path) = std::env::var_os("PLED_DOC_WORKER").filter(|p| !p.is_empty()) {
        return Ok(PathBuf::from(env_path));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for candidate_dir in [
            Some(dir),
            dir.parent(),
            // Cargo 1.100 test layout: target/<profile>/build/<pkg>/<hash>/out/<test>
            dir.ends_with("out")
                .then(|| dir.ancestors().nth(4))
                .flatten(),
        ]
        .into_iter()
        .flatten()
        {
            let candidate = candidate_dir.join(WORKER_BIN_NAME);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Ok(PathBuf::from(WORKER_BIN_NAME))
}
