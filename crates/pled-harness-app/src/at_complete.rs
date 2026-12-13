//! Path completion for `@` references (spec prompt-input feature 2).
//!
//! Candidates come from the project file index (`file_index`): the text
//! after `@` fuzzy-matches whole cwd-relative paths with `nucleo-matcher`, so
//! `@keys_pal` finds `crates/pled-harness-gui/src/keys_palette.rs` from any depth.
//! A bare `@` lists the cwd's top level, directories first. Results are
//! capped to [`MAX_AT_CANDIDATES`] rows; the match runs on a blocking thread
//! (`app::deferred`), never in draw.

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use crate::file_index::FileIndex;

#[cfg(test)]
#[path = "at_complete_tests.rs"]
mod at_complete_tests;

/// Maximum candidates displayed in the `@` reference popup.
pub const MAX_AT_CANDIDATES: usize = 20;

/// A path candidate for `@` completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtCandidate {
    /// Relative path with directory suffix `/` if it is a directory.
    pub path: String,
    pub is_dir: bool,
}

impl AtCandidate {
    fn new(path: &str) -> Self {
        Self {
            path: path.to_string(),
            is_dir: path.ends_with('/'),
        }
    }
}

/// Candidates for `query` — the partially typed path after `@` — from `index`.
pub fn complete_at_path(query: &str, index: &FileIndex) -> Vec<AtCandidate> {
    if query.is_empty() {
        return top_level(index);
    }
    let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    let mut buf = Vec::new();
    let (hits, _) = index.top(MAX_AT_CANDIDATES, |path| {
        // The path already typed in full (an accepted directory) is no
        // completion of itself.
        if path == query {
            return None;
        }
        pattern.score(Utf32Str::new(path, &mut buf), &mut matcher)
    });
    hits.into_iter()
        .map(|(_, path)| AtCandidate::new(path))
        .collect()
}

/// The cwd's own entries: directories first, then by name.
fn top_level(index: &FileIndex) -> Vec<AtCandidate> {
    let mut entries: Vec<&str> = index
        .paths()
        .iter()
        .map(|p| &**p)
        .filter(|p| !p.trim_end_matches('/').contains('/'))
        .collect();
    entries.sort_by_key(|p| (!p.ends_with('/'), *p));
    entries
        .into_iter()
        .take(MAX_AT_CANDIDATES)
        .map(AtCandidate::new)
        .collect()
}
