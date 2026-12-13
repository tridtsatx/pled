//! Bounded, read-only worktree queries: per-file patches and tracked changes.

mod dirty;
pub mod error;
pub mod git;
mod harden;

pub use dirty::is_dirty;
pub use error::VcsError;
pub use git::{DIFF_CAP_BYTES, FileDiff, FileStatus, GIT_TIMEOUT, STATUS_CAP_BYTES, file_diff};
