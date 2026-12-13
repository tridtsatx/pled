//! Re-exports for `git status`, `git log`, and `git diff` parsers.

pub use super::git_log_diff::{parse_git_diff, parse_git_log};
pub use super::git_status::parse_git_status;

#[cfg(test)]
#[path = "git_tests.rs"]
mod git_tests;
