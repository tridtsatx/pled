//! Per-result provenance, never parsed from the (untrusted) file text. Row offsets
//! follow every cut and prefix; only complete rows survive to the model boundary.

use std::borrow::Cow;
use std::ops::Range;
use std::path::PathBuf;
use std::time::SystemTime;

use crate::ToolCtx;

/// Borrowed only while the reader holds the path lock.
pub enum ReadSource<'a> {
    File(&'a str),
    Window { first: usize, lines: &'a [&'a str] },
}

/// The host captures the version under the lock, not when the batch finishes.
#[derive(Clone, Debug, PartialEq)]
pub enum ReadVersion {
    File {
        key: PathBuf,
        hash: u64,
        total: usize,
    },
    Window {
        key: PathBuf,
        len: u64,
        mtime: Option<SystemTime>,
        first: usize,
        hashes: Vec<u64>,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Rows(Vec<(usize, Range<usize>)>);

impl Rows {
    pub(crate) fn push(&mut self, index: usize, bytes: Range<usize>) {
        self.0.push((index, bytes));
    }

    fn merged(mut self) -> Vec<Range<usize>> {
        self.0.sort_unstable_by_key(|row| row.0);
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for (index, _) in self.0 {
            if let Some(last) = ranges.last_mut()
                && index <= last.end
            {
                last.end = last.end.max(index + 1);
            } else {
                ranges.push(index..index + 1);
            }
        }
        ranges
    }
}

/// Owned by one tool output (at most eight reads for a batch). Never persists
/// line hashes or source offsets in model history.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadDelivery(Vec<(ReadVersion, Rows)>);

impl ReadDelivery {
    pub(crate) fn add(&mut self, version: ReadVersion, rows: Rows) {
        self.0.push((version, rows));
    }

    pub(crate) fn shift(&mut self, by: usize) {
        for (_, rows) in &mut self.0 {
            for (_, bytes) in &mut rows.0 {
                bytes.start += by;
                bytes.end += by;
            }
        }
    }

    pub(crate) fn append(&mut self, mut other: Self, at: usize) {
        other.shift(at);
        self.0.append(&mut other.0);
    }

    fn cut(&mut self, removed: Range<usize>, inserted: usize) {
        for (_, rows) in &mut self.0 {
            rows.0.retain_mut(|(_, bytes)| {
                if bytes.end <= removed.start {
                    true
                } else if bytes.start >= removed.end {
                    bytes.start = bytes.start - removed.len() + inserted;
                    bytes.end = bytes.end - removed.len() + inserted;
                    true
                } else {
                    false
                }
            });
        }
    }

    pub fn cap_chars(&mut self, text: &str, cap: usize) -> String {
        pled_harness_types::truncate_head_tail_with(text, cap, |r, n| self.cut(r, n))
    }

    pub fn cap_bytes<'a>(&mut self, text: impl Into<Cow<'a, str>>, cap: usize) -> Cow<'a, str> {
        crate::registry::cap_output_bytes_with(text.into(), cap, |r, n| self.cut(r, n))
    }

    /// Confirm only after the final model-facing cap. Only a single result that
    /// covers the entire file can supersede a search (never union across versions).
    pub fn confirm(self, ctx: &ToolCtx) -> Vec<String> {
        let mut full = Vec::new();
        let mut workspace = None;
        for (version, rows) in self.0 {
            let ranges = rows.merged();
            if let ReadVersion::File { key, total, .. } = &version
                && (*total == 0 || matches!(&ranges[..], [r] if r.start == 0 && r.end == *total))
            {
                // The key is canonical: so must the root be, or a workspace reached
                // through a symlink leaves it absolute and no search ever matches it.
                let cwd = workspace.get_or_insert_with(|| {
                    pled_harness_types::path_key_of(
                        &crate::canonicalize_best_effort(&ctx.cwd),
                        cfg!(windows),
                    )
                });
                if let Some(path) = key.strip_prefix(&*cwd).unwrap_or(key).to_str() {
                    full.push(path.to_owned());
                }
            } else if ranges.is_empty() {
                continue;
            }
            ctx.host.ledger_confirm_read(&ctx.agent, version, &ranges);
        }
        full
    }
}
