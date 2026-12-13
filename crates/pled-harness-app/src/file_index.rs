//! The project file index: every path under the session cwd, walked once per
//! opening and shared by the `@` popup (`at_complete`) and the search's files
//! source (`ui::search`).
//!
//! The walk honours `.gitignore` (and `.ignore`, the git excludes), lists
//! dotfiles but never descends into `.git`, and stops at [`MAX_ENTRIES`]
//! entries or after [`WALK_BUDGET`], whichever comes first. It runs on a
//! blocking thread (`app::deferred`), never on the UI thread.
//!
//! Refresh is on demand only — no timer: the rising edge of "the search or
//! the `@` popup is up" asks for a walk (an opening), and so does a finished
//! turn while one of them is up ([`FileIndexState::turn_ended`]); the turn
//! may have written files. A cwd the index was not walked for asks too.
//!
//! Economy: owner [`FileIndexState`] on `AppState`; one index at a time
//! (a landing walk replaces it, `Arc` lets an in-flight `@` match finish on
//! the old one), capped at [`MAX_ENTRIES`] paths of 16 bytes plus the path
//! each. It stays between openings so the next opening answers at once
//! while its refresh walks.

use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(test)]
#[path = "file_index_tests.rs"]
mod file_index_tests;

/// Most paths one index holds.
pub const MAX_ENTRIES: usize = 50_000;
/// Longest a walk runs; what it found by then is the index.
pub const WALK_BUDGET: Duration = Duration::from_secs(2);

/// Paths under one root: cwd-relative, `/`-separated, directories with a
/// trailing `/`, sorted bytewise (so membership is a binary search).
#[derive(Debug, Default)]
pub struct FileIndex {
    root: PathBuf,
    paths: Vec<Box<str>>,
}

impl FileIndex {
    /// Walk `root` under the default caps. Blocking filesystem work.
    pub fn build(root: &Path) -> Self {
        Self::build_capped(root, MAX_ENTRIES, WALK_BUDGET)
    }

    pub(crate) fn build_capped(root: &Path, max_entries: usize, budget: Duration) -> Self {
        let started = Instant::now();
        // A symlinked cwd walks its target; paths stay relative to it.
        let walk_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let mut builder = ignore::WalkBuilder::new(&walk_root);
        builder
            .hidden(false)
            .git_ignore(true)
            .require_git(false)
            .parents(true)
            .filter_entry(|entry| entry.file_name() != ".git");

        let mut paths = Vec::new();
        let mut capped = false;
        for entry in builder.build() {
            if paths.len() >= max_entries || started.elapsed() >= budget {
                capped = true;
                break;
            }
            let Ok(entry) = entry else { continue };
            if entry.depth() == 0 {
                continue;
            }
            // A path that is not UTF-8 could not be typed after `@` anyway.
            let Some(rel) = entry
                .path()
                .strip_prefix(&walk_root)
                .ok()
                .and_then(Path::to_str)
            else {
                continue;
            };
            let is_dir = entry.file_type().is_some_and(|ft| ft.is_dir());
            // Paths are `/`-separated everywhere; on Unix a `\` is part of a name.
            let mut path = if cfg!(windows) {
                rel.replace('\\', "/")
            } else {
                rel.to_string()
            };
            if is_dir {
                path.push('/');
            }
            paths.push(path.into_boxed_str());
        }
        if capped {
            log::info!(
                "file index of {} stopped at {} entries after {:?}",
                root.display(),
                paths.len(),
                started.elapsed()
            );
        }
        paths.sort_unstable();
        Self {
            root: root.to_path_buf(),
            paths,
        }
    }

    /// An index of exactly `paths` — what a walk of `root` would have found.
    pub fn from_paths(root: impl Into<PathBuf>, paths: &[&str]) -> Self {
        let mut paths: Vec<Box<str>> = paths.iter().map(|p| Box::from(*p)).collect();
        paths.sort_unstable();
        Self {
            root: root.into(),
            paths,
        }
    }

    /// The cwd this index was walked for (as given, not canonicalized).
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn paths(&self) -> &[Box<str>] {
        &self.paths
    }

    pub fn len(&self) -> usize {
        self.paths.len()
    }

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    pub fn contains(&self, path: &str) -> bool {
        self.paths.binary_search_by(|p| (**p).cmp(path)).is_ok()
    }

    /// The `limit` best paths by `score` (`None` = no match), best first —
    /// ties go to the shorter path, then to path order — and how many
    /// matched in all. Only the kept ones are sorted.
    pub fn top(
        &self,
        limit: usize,
        mut score: impl FnMut(&str) -> Option<u32>,
    ) -> (Vec<(u32, &str)>, usize) {
        let mut hits: Vec<(u32, usize)> = self
            .paths
            .iter()
            .enumerate()
            .filter_map(|(i, path)| Some((score(path)?, i)))
            .collect();
        let total = hits.len();
        let key = |&(score, i): &(u32, usize)| (Reverse(score), self.paths[i].len(), i);
        if hits.len() > limit {
            hits.select_nth_unstable_by_key(limit, key);
            hits.truncate(limit);
        }
        hits.sort_unstable_by_key(key);
        let hits = hits
            .into_iter()
            .map(|(score, i)| (score, &*self.paths[i]))
            .collect();
        (hits, total)
    }
}

/// The index and its walk bookkeeping. Owner: `AppState`.
#[derive(Debug, Default)]
pub struct FileIndexState {
    index: Option<Arc<FileIndex>>,
    /// A walk was asked for and has not started yet.
    want: bool,
    /// The root a walk is running for — at most one walk at a time.
    in_flight: Option<PathBuf>,
    /// The search or the `@` popup was up at the last dispatch.
    in_use: bool,
}

impl FileIndexState {
    /// The index, when the last walk ran for `cwd`.
    pub fn ready_for(&self, cwd: &Path) -> Option<&Arc<FileIndex>> {
        self.index.as_ref().filter(|index| index.root() == cwd)
    }

    /// Called once per loop pass before the deferred jobs go out, with
    /// whether the search or the `@` popup is up now. Returns the root to
    /// walk when a walk is due and none is running.
    pub fn claim_walk(&mut self, cwd: &Path, in_use: bool) -> Option<PathBuf> {
        if in_use && !self.in_use {
            self.want = true;
        }
        self.in_use = in_use;
        if in_use && self.ready_for(cwd).is_none() && self.in_flight.as_deref() != Some(cwd) {
            self.want = true;
        }
        if !self.want || self.in_flight.is_some() {
            return None;
        }
        self.want = false;
        self.in_flight = Some(cwd.to_path_buf());
        Some(cwd.to_path_buf())
    }

    /// A turn finished: it may have written files, so an index somebody is
    /// looking at walks again. Otherwise the next opening refreshes it.
    pub fn turn_ended(&mut self) {
        if self.in_use {
            self.want = true;
        }
    }

    /// A walk landed: it replaces the index.
    pub fn finish_walk(&mut self, index: FileIndex) {
        self.in_flight = None;
        self.index = Some(Arc::new(index));
    }
}
