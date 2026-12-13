//! Sandbox checks of the built-in file tools.
//!
//! Every tool that names a path asks [`ToolCtx::check_path`] (or
//! [`ToolCtx::check_remove`]) and operates on the path it returns: the
//! symlink-resolved one the decision was made on. With no policy, or a policy in
//! `off` mode, the path comes back as given and nothing is refused. A refusal is
//! a [`ToolError::Denied`] whose text says what was refused, which rule did it
//! and how the user can allow it (`pled_harness_sandbox::explain_denial`).
//!
//! A directory walker checks its root once and then filters entries with the
//! root's [`WalkFilter`]: it carries only the secret rules that lie inside the
//! root, so the common case (none) costs nothing per entry. Ancestors of a
//! denied path stay listable; only the denied subtree is cut.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use pled_harness_sandbox::{Access, SandboxPolicy, is_within};

use crate::host::ToolCtx;
use crate::output::ToolError;

/// A session's policy as the tools use it; cheap to clone into a blocking task.
#[derive(Clone, Default)]
pub struct PathGate {
    policy: Option<Arc<SandboxPolicy>>,
}

impl PathGate {
    pub fn new(policy: Option<Arc<SandboxPolicy>>) -> Self {
        Self { policy }
    }

    fn enforced(&self) -> Option<&SandboxPolicy> {
        self.policy.as_deref().filter(|policy| policy.is_enforced())
    }

    /// The resolved `path` when `access` is allowed. `path` is absolute, or
    /// relative to the project root; unenforced, it is returned unchanged.
    pub fn check(&self, path: &Path, access: Access) -> Result<PathBuf, ToolError> {
        match self.enforced() {
            None => Ok(path.to_path_buf()),
            Some(policy) => pled_harness_sandbox::check_path(policy, path, access).map_err(refused),
        }
    }

    /// [`Self::check`] for the source of a delete or rename.
    pub fn check_remove(&self, path: &Path) -> Result<PathBuf, ToolError> {
        match self.enforced() {
            None => Ok(path.to_path_buf()),
            Some(policy) => pled_harness_sandbox::check_remove(policy, path).map_err(refused),
        }
    }

    /// Whether the sandbox hides anything below `root` (already checked, canonical):
    /// a walker that is not confined by the OS layer would show it.
    pub fn hides_inside(&self, root: &Path) -> bool {
        !self.walk_filter(root).rules.is_empty()
    }

    /// The per-entry filter for a walk of `root` (already checked, canonical).
    pub fn walk_filter(&self, root: &Path) -> WalkFilter {
        let Some(policy) = self.enforced() else {
            return WalkFilter::default();
        };
        let fold = policy.case_insensitive_paths;
        let depth = root.components().count();
        let rules = policy
            .denied_read
            .iter()
            .filter(|rule| is_within(rule, root, fold))
            .map(|rule| rule.components().skip(depth).collect())
            .collect();
        WalkFilter { rules, fold }
    }
}

/// Which entries of a walk the sandbox hides; paths are relative to the walk root.
#[derive(Clone, Debug, Default)]
pub struct WalkFilter {
    rules: Vec<PathBuf>,
    fold: bool,
}

impl WalkFilter {
    /// Whether the entry `rel` (and, for a directory, its subtree) may be shown.
    pub fn allows(&self, rel: &Path) -> bool {
        !self
            .rules
            .iter()
            .any(|rule| is_within(rel, rule, self.fold))
    }
}

fn refused(denied: pled_harness_sandbox::Denied) -> ToolError {
    ToolError::Denied(pled_harness_sandbox::explain_denial(&denied))
}

impl ToolCtx {
    /// The session's policy for work off the async path (a blocking task).
    pub fn path_gate(&self) -> PathGate {
        PathGate::new(self.host.sandbox_policy())
    }

    /// Check `access` to `path` (relative to the working directory); returns
    /// the resolved path to operate on.
    pub fn check_path(&self, path: &Path, access: Access) -> Result<PathBuf, ToolError> {
        self.path_gate().check(&self.resolve(path), access)
    }

    /// [`Self::check_path`] for the source of a delete or rename.
    pub fn check_remove(&self, path: &Path) -> Result<PathBuf, ToolError> {
        self.path_gate().check_remove(&self.resolve(path))
    }

    /// `path` as a directory or file to read, or the working directory when none was given.
    pub fn check_read_root(&self, path: Option<&str>) -> Result<PathBuf, ToolError> {
        match path {
            Some(path) => self.check_path(Path::new(path), Access::Read),
            None => self.check_path(&self.cwd, Access::Read),
        }
    }
}

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod sandbox_tests;
