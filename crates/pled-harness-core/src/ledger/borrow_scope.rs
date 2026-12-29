//! Borrow scopes, glob matching, and off-mutex tree-sitter symbol resolution
//! via `pled_harness_outline`.

use std::ops::Range;
use std::path::{Path, PathBuf};

use globset::{GlobBuilder, GlobMatcher};
use pled_harness_outline::{Lang, OutlineOpts, find_symbol, outline};

use super::ranges::{describe, overlaps};
use super::snapshot;

/// Logical scope of a borrow on a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BorrowScope {
    /// Entire file (or all files matching the borrow's glob).
    Whole,
    /// Specific 0-based, half-open line ranges within the file.
    Lines(Vec<Range<usize>>),
    /// A declaration resolved via `pled_harness_outline`.
    Symbol { name: String, lines: Range<usize> },
}

impl BorrowScope {
    pub(super) fn overlaps(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Whole, _) | (_, Self::Whole) => true,
            (Self::Symbol { name: a, lines: la }, Self::Symbol { name: b, lines: lb }) => {
                a == b || overlaps(la, lb)
            }
            (Self::Symbol { lines: a, .. }, Self::Lines(bs))
            | (Self::Lines(bs), Self::Symbol { lines: a, .. }) => bs.iter().any(|b| overlaps(a, b)),
            (Self::Lines(as_), Self::Lines(bs)) => {
                as_.iter().any(|a| bs.iter().any(|b| overlaps(a, b)))
            }
        }
    }

    pub(super) fn describe(&self) -> String {
        match self {
            Self::Whole => "the whole file".to_string(),
            Self::Symbol { name, lines } => {
                format!("symbol `{name}` ({})", describe(lines, "L"))
            }
            Self::Lines(ranges) if ranges.is_empty() => "no lines".to_string(),
            Self::Lines(ranges) => {
                let parts: Vec<String> = ranges.iter().take(4).map(|r| describe(r, "L")).collect();
                if ranges.len() > 4 {
                    format!("lines {}, ...", parts.join(", "))
                } else {
                    format!("lines {}", parts.join(", "))
                }
            }
        }
    }
}

pub(super) fn compile_glob(glob: Option<&str>) -> Result<Option<GlobMatcher>, String> {
    let Some(raw) = glob.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let matcher = GlobBuilder::new(raw)
        .literal_separator(false)
        .build()
        .map_err(|err| format!("invalid borrow glob `{raw}`: {err}"))?
        .compile_matcher();
    Ok(Some(matcher))
}

pub(super) fn path_matches_glob(
    matcher: &GlobMatcher,
    raw_glob: Option<&str>,
    path: &Path,
) -> bool {
    if matcher.is_match(path) {
        return true;
    }
    if let Some(name) = path.file_name()
        && matcher.is_match(name)
    {
        return true;
    }
    let is_abs_glob = raw_glob.is_some_and(|g| Path::new(g).is_absolute());
    if !is_abs_glob {
        let parts: Vec<_> = path.components().collect();
        for start in 1..parts.len() {
            let mut suffix = PathBuf::new();
            for part in &parts[start..] {
                suffix.push(part.as_os_str());
            }
            if matcher.is_match(&suffix) {
                return true;
            }
        }
    }
    false
}

/// Resolve a symbol name to its 0-based line range using `pled_harness_outline`.
/// Always runs off the ledger mutex (and on the blocking pool).
pub(super) async fn resolve_symbol_scope(
    path: &Path,
    source: &str,
    symbol: &str,
) -> Option<BorrowScope> {
    let lang = Lang::from_path(path)?;
    let opts = OutlineOpts::default();
    if source.len() > opts.max_input_bytes {
        return None;
    }
    let owned = source.to_string();
    let query = symbol.to_string();
    tokio::task::spawn_blocking(move || {
        let parsed = outline(&owned, lang, &opts).ok()?;
        let hits = find_symbol(&parsed, &query);
        let first = hits.first()?;
        let mut start = first.lines.start;
        let mut end = first.lines.end;
        for hit in &hits[1..] {
            start = start.min(hit.lines.start);
            end = end.max(hit.lines.end);
        }
        Some(BorrowScope::Symbol {
            name: query,
            lines: start..end,
        })
    })
    .await
    .ok()
    .flatten()
}

/// Compute the borrow scope outside every mutex: explicit symbol via
/// `pled_harness_outline` when available, else touched line diff, else whole file.
pub(super) async fn resolve_borrow_scope(
    path: &Path,
    symbol: Option<&str>,
    current: Option<&str>,
    proposed: Option<&str>,
) -> BorrowScope {
    if let (Some(sym), Some(text)) = (symbol.map(str::trim).filter(|s| !s.is_empty()), current)
        && let Some(scope) = resolve_symbol_scope(path, text, sym).await
    {
        return scope;
    }
    if let (Some(cur), Some(prop)) = (current, proposed) {
        let heavy = cur.len().max(prop.len()) > 32 * 1024;
        let ranges = if heavy {
            let cur = cur.to_string();
            let prop = prop.to_string();
            tokio::task::spawn_blocking(move || snapshot::touched(&cur, &prop))
                .await
                .unwrap_or_default()
        } else {
            snapshot::touched(cur, prop)
        };
        return BorrowScope::Lines(ranges);
    }
    BorrowScope::Whole
}
