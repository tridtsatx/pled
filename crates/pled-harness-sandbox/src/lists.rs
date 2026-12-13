//! Turning the entries of one list (config, project file, built-ins) into
//! canonical paths, collecting a warning for every entry that cannot be used.

use std::fmt;
use std::path::{Path, PathBuf};

use pled_harness_types::config::sandbox_config::{
    MAX_LIST_ENTRIES, validate_domain, validate_path_entry,
};

use crate::expand::{ExpandCtx, expand_entry};
use crate::fsresolve::{is_within, resolve_path};
use crate::resolve::ResolveEnv;

/// Longest entry text quoted in a warning.
const WARN_ENTRY_CHARS: usize = 120;

/// Where an entry came from; decides what it may contain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryOrigin {
    /// The user's `[sandbox]` section: absolute paths, `~`, `$VAR`.
    Config,
    /// `.pled/sandbox.toml`: also project-relative paths, no `$VAR`.
    ProjectFile,
    /// pled's own lists.
    Builtin,
}

impl fmt::Display for EntryOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Config => "[sandbox]",
            Self::ProjectFile => ".pled/sandbox.toml",
            Self::Builtin => "built-in list",
        })
    }
}

/// Something in the inputs that was dropped or looks wrong. Never fatal.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ResolveWarning {
    #[error("{origin}: ignored {list} entry '{entry}': {reason}")]
    BadEntry {
        origin: EntryOrigin,
        list: &'static str,
        entry: String,
        reason: String,
    },
    #[error("{origin}: {list} has more than {limit} entries; the rest are ignored")]
    TooManyEntries {
        origin: EntryOrigin,
        list: &'static str,
        limit: usize,
    },
    #[error("{0}: project sandbox file ignored")]
    ProjectFileIgnored(String),
    #[error(
        "project root {root} lies inside {rule}, which is denied; access there will be refused"
    )]
    ProjectRootDenied { root: PathBuf, rule: PathBuf },
    #[error(
        "{git_file} points at a git directory that does not link back to this project ({reason}); \
         git commands cannot write the repository (add its directory to sandbox.allow_write to allow it)"
    )]
    WorktreeUnverified { git_file: PathBuf, reason: String },
}

pub(crate) struct Lists<'a> {
    env: &'a ResolveEnv,
    root: &'a Path,
    pub warnings: Vec<ResolveWarning>,
}

impl<'a> Lists<'a> {
    pub fn new(env: &'a ResolveEnv, root: &'a Path) -> Self {
        Self {
            env,
            root,
            warnings: Vec::new(),
        }
    }

    /// Canonical paths of `entries`; unusable ones become warnings.
    pub fn paths(
        &mut self,
        entries: &[String],
        origin: EntryOrigin,
        list: &'static str,
    ) -> Vec<PathBuf> {
        self.capped(entries, origin, list)
            .into_iter()
            .filter_map(|raw| match self.path(raw, origin) {
                Ok(path) => Some(path),
                Err(reason) => {
                    self.warn_bad(origin, list, raw, reason);
                    None
                }
            })
            .collect()
    }

    /// Canonical paths of built-in entries given as `&str`.
    pub fn builtin(&mut self, entries: impl IntoIterator<Item = &'static str>) -> Vec<PathBuf> {
        let owned: Vec<String> = entries.into_iter().map(str::to_owned).collect();
        self.paths(&owned, EntryOrigin::Builtin, "built-in")
    }

    /// Canonical forms of paths pled itself supplies (already absolute).
    pub fn given(&mut self, paths: &[PathBuf], list: &'static str) -> Vec<PathBuf> {
        paths
            .iter()
            .filter_map(|path| match resolve_path(path) {
                Ok(resolved) => Some(resolved),
                Err(err) => {
                    let raw = path.to_string_lossy();
                    self.warn_bad(EntryOrigin::Builtin, list, &raw, err.to_string());
                    None
                }
            })
            .collect()
    }

    /// Normalized `network_allow` domains of `entries`.
    pub fn domains(
        &mut self,
        entries: &[String],
        origin: EntryOrigin,
        list: &'static str,
    ) -> Vec<String> {
        self.capped(entries, origin, list)
            .into_iter()
            .filter_map(|raw| match validate_domain(raw) {
                Ok(domain) => Some(domain),
                Err(reason) => {
                    self.warn_bad(origin, list, raw, reason.to_string());
                    None
                }
            })
            .collect()
    }

    pub fn warn(&mut self, warning: ResolveWarning) {
        self.warnings.push(warning);
    }

    fn path(&self, raw: &str, origin: EntryOrigin) -> Result<PathBuf, String> {
        let from_project = origin == EntryOrigin::ProjectFile;
        let entry = validate_path_entry(raw, from_project)?;
        let expanded = expand_entry(
            &entry,
            &ExpandCtx {
                home: &self.env.home,
                vars: &self.env.vars,
                allow_vars: origin == EntryOrigin::Config,
                base: from_project.then_some(self.root),
            },
        )
        .map_err(|err| err.to_string())?;
        resolve_path(&expanded).map_err(|err| err.to_string())
    }

    /// The first [`MAX_LIST_ENTRIES`] entries, with one warning when there are more.
    fn capped<'e>(
        &mut self,
        entries: &'e [String],
        origin: EntryOrigin,
        list: &'static str,
    ) -> Vec<&'e str> {
        if entries.len() > MAX_LIST_ENTRIES {
            self.warn(ResolveWarning::TooManyEntries {
                origin,
                list,
                limit: MAX_LIST_ENTRIES,
            });
        }
        entries
            .iter()
            .take(MAX_LIST_ENTRIES)
            .map(String::as_str)
            .collect()
    }

    fn warn_bad(&mut self, origin: EntryOrigin, list: &'static str, raw: &str, reason: String) {
        let mut chars = raw.chars();
        let mut entry: String = chars.by_ref().take(WARN_ENTRY_CHARS).collect();
        if chars.next().is_some() {
            entry.push('…');
        }
        self.warn(ResolveWarning::BadEntry {
            origin,
            list,
            entry,
            reason,
        });
    }
}

/// `paths` without the entries covered by another entry (or repeated); order kept.
pub(crate) fn prune_covered(paths: Vec<PathBuf>, fold_case: bool) -> Vec<PathBuf> {
    let keep: Vec<bool> = paths
        .iter()
        .enumerate()
        .map(|(index, path)| {
            !paths.iter().enumerate().any(|(other_index, other)| {
                other_index != index
                    && is_within(path, other, fold_case)
                    && (other_index < index || !is_within(other, path, fold_case))
            })
        })
        .collect();
    paths
        .into_iter()
        .zip(keep)
        .filter_map(|(path, keep)| keep.then_some(path))
        .collect()
}

/// `domains` without repeats, order kept.
pub(crate) fn dedup(domains: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    domains
        .into_iter()
        .filter(|domain| seen.insert(domain.clone()))
        .collect()
}

#[cfg(test)]
#[path = "lists_tests.rs"]
mod lists_tests;
