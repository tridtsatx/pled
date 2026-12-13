//! Whether the worktree has uncommitted changes — the status row's `✓` / `±`.

use std::path::Path;

use crate::error::VcsError;
use crate::git::run_git;

/// Enough of `git status` to see one changed path; the rest is not read.
const DIRTY_CAP_BYTES: usize = 4096;

/// `git status --porcelain=v1 -uno`: any tracked path changed (staged or not)
/// makes the tree dirty; untracked files do not. `--no-optional-locks` keeps
/// the probe from taking the index lock under the user's own git commands.
/// Bounded by [`crate::GIT_TIMEOUT`] (the process group is killed on expiry)
/// and [`DIRTY_CAP_BYTES`] of output.
pub async fn is_dirty(cwd: &Path) -> Result<bool, VcsError> {
    let args = ["--no-optional-locks", "status", "--porcelain=v1", "-uno"].map(String::from);
    let out = run_git(&args, cwd, DIRTY_CAP_BYTES).await?;
    Ok(out.stdout.iter().any(|b| !b.is_ascii_whitespace()))
}

#[cfg(test)]
#[path = "dirty_tests.rs"]
mod dirty_tests;
