//! In-process path checks for the built-in file tools (and any other code that
//! touches files on the agent's behalf).
//!
//! Every function resolves the path first ([`resolve_path`]): symlinks and `..`
//! are followed the way the OS follows them, a not-yet-existing target is
//! judged by its longest existing ancestor, and what cannot be resolved
//! faithfully is refused. The decision is made on the resolved path, which is
//! also what is returned — operate on that, not on the string you were given.

use std::path::{Component, Path, PathBuf};

use pled_harness_types::{Access, ReadScope, SandboxPolicy};

use crate::fsresolve::{is_within, resolve_path};

/// Why a path was refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DenyReason {
    /// The path cannot be resolved faithfully (see [`crate::PathError`]).
    #[error("{0}")]
    Unresolvable(String),
    /// Under a secret or user-denied path.
    #[error("it is under {}, which is protected as a secret", .rule.display())]
    Secret { rule: PathBuf },
    /// Under a read-only carve-out.
    #[error("it is under {}, which is read-only", .rule.display())]
    ReadOnly { rule: PathBuf },
    /// Removing or renaming it would take a protected path with it.
    #[error("it contains {}, which is protected", .rule.display())]
    ContainsProtected { rule: PathBuf },
    /// Not under the project, an allowed directory, the session tmp or a cache.
    #[error("it is outside the writable directories")]
    OutsideWritableRoots,
    /// Not under the project or any directory the strict sandbox shows.
    #[error("it is outside the directories visible in strict mode")]
    OutsideVisibleRoots,
}

/// A refused operation.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("sandbox: {} of {} refused: {reason}", .access.as_str(), .path.display())]
pub struct Denied {
    /// The resolved path, or the absolute input when it could not be resolved.
    pub path: PathBuf,
    pub access: Access,
    pub reason: DenyReason,
}

/// Check that `access` to `path` is allowed by `policy`; returns the resolved
/// path to operate on. A relative `path` is taken relative to the project root.
/// With `mode = off` nothing is checked and the absolute path is returned.
///
/// Write access follows a final symlink (`open` does): a link inside the
/// project that points out of it is judged by its target. For `unlink` and
/// `rename` sources use [`check_remove`], which judges the entry itself.
pub fn check_path(policy: &SandboxPolicy, path: &Path, access: Access) -> Result<PathBuf, Denied> {
    let absolute = absolute(policy, path);
    if !policy.is_enforced() {
        return Ok(absolute);
    }
    let resolved = resolve_path(&absolute).map_err(|err| Denied {
        path: absolute,
        access,
        reason: DenyReason::Unresolvable(err.to_string()),
    })?;
    verdict(policy, &resolved, access)
        .map(|()| resolved.clone())
        .map_err(|reason| Denied {
            path: resolved,
            access,
            reason,
        })
}

/// Like [`check_path`] with [`Access::Write`] for the source of a delete or
/// rename: the directory entry itself is judged (a symlink is not followed),
/// and the operation is refused when it would take a protected path with it
/// (`rm -rf .pled` while `.pled/sandbox.toml` is read-only).
pub fn check_remove(policy: &SandboxPolicy, path: &Path) -> Result<PathBuf, Denied> {
    let absolute = absolute(policy, path);
    if !policy.is_enforced() {
        return Ok(absolute);
    }
    let denied = |path: PathBuf, reason| Denied {
        path,
        access: Access::Write,
        reason,
    };
    let entry = match (absolute.parent(), absolute.components().next_back()) {
        (Some(parent), Some(Component::Normal(name))) => resolve_path(parent)
            .map(|parent| parent.join(name))
            .map_err(|err| denied(absolute.clone(), DenyReason::Unresolvable(err.to_string())))?,
        _ => resolve_path(&absolute)
            .map_err(|err| denied(absolute.clone(), DenyReason::Unresolvable(err.to_string())))?,
    };
    verdict(policy, &entry, Access::Write).map_err(|reason| denied(entry.clone(), reason))?;
    let fold = policy.case_insensitive_paths;
    let protected = policy
        .denied_write
        .iter()
        .chain(&policy.denied_read)
        .find(|rule| is_within(rule, &entry, fold));
    match protected {
        Some(rule) => Err(denied(
            entry,
            DenyReason::ContainsProtected { rule: rule.clone() },
        )),
        None => Ok(entry),
    }
}

fn absolute(policy: &SandboxPolicy, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        policy.project_root.join(path)
    }
}

/// The decision for an already resolved path.
fn verdict(policy: &SandboxPolicy, path: &Path, access: Access) -> Result<(), DenyReason> {
    let fold = policy.case_insensitive_paths;

    if let Some(rule) = covering_root(&policy.denied_read, path, fold) {
        return Err(DenyReason::Secret { rule: rule.clone() });
    }
    match access {
        Access::Write => {
            if let Some(rule) = covering_root(&policy.denied_write, path, fold) {
                return Err(DenyReason::ReadOnly { rule: rule.clone() });
            }
            if covering_root(&policy.writable_roots, path, fold).is_none() {
                return Err(DenyReason::OutsideWritableRoots);
            }
        }
        Access::Read => match policy.read_scope {
            ReadScope::Everywhere => {}
            ReadScope::Listed => {
                if covering_root(&policy.read_only_roots, path, fold).is_none()
                    && covering_root(&policy.writable_roots, path, fold).is_none()
                {
                    return Err(DenyReason::OutsideVisibleRoots);
                }
            }
        },
    }
    Ok(())
}

pub(crate) fn covering_root<'a>(
    roots: &'a [PathBuf],
    path: &Path,
    fold: bool,
) -> Option<&'a PathBuf> {
    roots.iter().find(|root| is_within(path, root, fold))
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod check_tests;
