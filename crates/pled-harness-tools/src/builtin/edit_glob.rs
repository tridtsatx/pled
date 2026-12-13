//! `edit` with `files`: one exact or regex replacement across every file a glob
//! names, as one reviewable change — what `sed -i` over `find` would do, with
//! a diff the user approves and the ledger's checks.
//!
//! The scan runs unlocked on the shared walk (`walk::shared`, the files `glob`
//! lists for the same pattern) and only finds the files with a match, within
//! [`MAX_SCAN_FILES`] files and [`MAX_SCAN_BYTES`] read. At most
//! [`MAX_GLOB_FILES`] files may change; they are then locked together, re-read
//! and replaced on the locked text, and each passes `ledger_check` before any
//! is written (all or nothing) as a `WriteIntent::Replace`: computed on the
//! current text and reviewed whole, it needs no prior read of the files, and the
//! ledger records every write. Matching is exact (line endings aside) or the
//! regex: a lenient guess repeated over two hundred files is not one anybody
//! can review. Credential and secret files are never loaded; they are named.

use std::fmt::Write as _;
use std::path::PathBuf;

use super::edit_match::{self, Leniency};
use super::edit_replace::{self, FileText, Miss, Replace, dominant_crlf};
use super::helpers::{
    canonicalize_best_effort, files_subject, is_outside_workspace, permission_title, preview_body,
    read_text_file,
};
use super::landing::{self, FileWrite};
use crate::registry::{MAX_PERMISSION_DETAIL_BYTES, MAX_SOURCE_FILE_BYTES, cap_output_bytes};
use crate::{PermissionSubject, ToolCtx, ToolError, ToolFileSnapshot, ToolOutput, WriteIntent};
use pled_harness_sandbox::Access;

/// Files one glob-wide replace may change.
const MAX_GLOB_FILES: usize = 200;
/// Files a glob may name before the scan refuses to read them all.
const MAX_SCAN_FILES: usize = 20_000;
/// Bytes the scan may read in all, matching or not.
const MAX_SCAN_BYTES: u64 = 256 << 20;
/// Bytes of the files a replace changes: each is held as old and new text (and
/// a diff) until the write lands.
const MAX_CHANGED_BYTES: u64 = 32 << 20;
/// Bytes sniffed for a NUL to call a file binary (as `registry::read_source_file`).
const BINARY_SNIFF_BYTES: usize = 8192;
/// Files listed by name in the result.
const LISTED_FILES: usize = 50;
/// Ledger notes quoted in the result.
const LISTED_NOTES: usize = 5;
/// Characters of the combined diff shown back to the model.
const SAMPLE_DIFF_CHARS: usize = 2_000;
/// Room the permission detail keeps after the per-file stat lines.
const DETAIL_NOTE_BYTES: usize = 256;

const STRICT: Leniency = Leniency {
    fuzzy: false,
    loose: false,
};

/// What the unlocked scan found.
struct Scan {
    /// (absolute path, path relative to the working directory) of each file
    /// with at least one match.
    paths: Vec<(PathBuf, String)>,
    /// Matching-by-name files skipped as credentials or secrets.
    protected: Vec<String>,
    /// Matching-by-name files the sandbox does not let this session write.
    refused: usize,
}

/// One file's change, ready to diff and write.
struct Planned {
    full: PathBuf,
    rel: String,
    original: String,
    new: String,
    count: usize,
}

pub(crate) async fn call(
    ctx: &ToolCtx,
    glob: &str,
    r: Replace<'_>,
) -> Result<ToolOutput, ToolError> {
    let r = Replace {
        replace_all: true,
        occurrence: None,
        ..r
    };
    let scan = scan(ctx, glob, r).await?;
    let full_paths: Vec<PathBuf> = scan.paths.iter().map(|(full, _)| full.clone()).collect();
    let held = landing::lock(ctx, &full_paths).await?;

    let mut planned = Vec::with_capacity(scan.paths.len());
    let mut unchanged = Vec::new();
    for (full, rel) in scan.paths {
        // Gone, grown or turned binary since the scan: left alone like a file
        // whose match is gone.
        let Ok(original) = read_text_file(&full, &rel).await else {
            unchanged.push(rel);
            continue;
        };
        let mut text = FileText::parse(&original);
        match edit_replace::apply(&mut text, r, STRICT, &rel) {
            Ok(done) => planned.push(Planned {
                new: text.render(),
                full,
                rel,
                original,
                count: done.count,
            }),
            Err(Miss::NotFound) => unchanged.push(rel),
            Err(Miss::Refused(why)) => return Err(ToolError::invalid(why)),
        }
    }
    if planned.is_empty() {
        return Err(ToolError::invalid(format!(
            "no file matching `{glob}` still had a match once locked; nothing was written"
        )));
    }

    let mut notes = Vec::new();
    let mut problems = Vec::new();
    for p in &planned {
        let checked = ctx
            .host
            .ledger_check(
                &ctx.agent,
                &p.full,
                WriteIntent::Replace,
                Some(p.original.as_str()),
                Some(p.new.as_str()),
            )
            .await;
        match checked {
            Ok(pass) => notes.extend(pass.note),
            Err(ToolError::Failed(why)) => problems.push(format!("{}: {why}", p.rel)),
            Err(other) => return Err(other),
        }
    }
    if !problems.is_empty() {
        let text = format!(
            "No file was written: the ledger refused {} of the {} file(s).\n\n{}",
            problems.len(),
            planned.len(),
            problems.join("\n\n")
        );
        return Err(ToolError::invalid(text));
    }

    // Every file's diff in one `spawn_blocking`; `planned` moves in and back out.
    let (planned, diffs) = tokio::task::spawn_blocking(move || {
        let diffs: Vec<(String, pled_harness_types::DiffStat)> = planned
            .iter()
            .map(|p| pled_harness_render::unified_diff(&p.original, &p.new, &p.rel, 3))
            .collect();
        (planned, diffs)
    })
    .await
    .map_err(|err| ToolError::failed(format!("diff task failed: {err}")))?;

    let names: Vec<&str> = planned.iter().map(|p| p.rel.as_str()).collect();
    let subject = match names.as_slice() {
        [one] => (*one).to_string(),
        many => files_subject(many),
    };
    let outside = planned
        .iter()
        .any(|p| is_outside_workspace(&p.full, &ctx.cwd));
    ctx.require_permission_on(
        Some(PermissionSubject::Paths(
            planned.iter().map(|p| p.full.clone()).collect(),
        )),
        permission_title("Edit", &subject, outside),
        permission_detail(&planned, &diffs),
        None,
    )
    .await?;

    let combined: String = diffs.iter().map(|(diff, _)| diff.as_str()).collect();
    let text = result_text(
        glob,
        &planned,
        &unchanged,
        &scan.protected,
        &notes,
        &combined,
    );
    let stat = diffs.iter().fold(
        pled_harness_types::DiffStat {
            added: 0,
            removed: 0,
        },
        |acc, (_, s)| pled_harness_types::DiffStat {
            added: acc.added.saturating_add(s.added),
            removed: acc.removed.saturating_add(s.removed),
        },
    );
    let snapshots: Vec<ToolFileSnapshot> = planned
        .iter()
        .map(|p| ToolFileSnapshot {
            path: p.full.clone(),
            // Frozen under the same joint write lock as the re-read.
            canonical: canonicalize_best_effort(&p.full),
            before: Some(p.original.clone()),
            after: Some(p.new.clone()),
        })
        .collect();
    let writes = planned
        .into_iter()
        .map(|p| FileWrite {
            full_path: p.full,
            rel: p.rel,
            original: Some(p.original),
            new: p.new,
            create_parent: false,
        })
        .collect();
    landing::land(ctx, super::edit::NAME, writes, held, text.clone()).await?;

    Ok(ToolOutput::text(text)
        .with_title(format!("Edit {subject}"))
        .with_preview(preview_body(&combined))
        .with_diff(stat)
        .with_files(snapshots))
}

/// The files under the working directory that `glob` names (as the `glob`
/// tool matches: the relative path or the file name) and that hold a match.
async fn scan(ctx: &ToolCtx, glob: &str, r: Replace<'_>) -> Result<Scan, ToolError> {
    let matcher = Matcher::new(r)?;
    let pattern = globset::GlobBuilder::new(glob)
        .literal_separator(false)
        .build()
        .map_err(|err| ToolError::invalid(format!("invalid glob pattern: {err}")))?
        .compile_matcher();
    let root = canonicalize_best_effort(&ctx.cwd);
    let gate = ctx.path_gate();
    let glob = glob.to_string();
    let cancel = ctx.cancel.clone();
    tokio::task::spawn_blocking(move || -> Result<Scan, ToolError> {
        let entries = crate::walk::shared().collect(
            &root,
            crate::walk::WalkOptions {
                include_hidden: false,
                max_depth: None,
            },
            &cancel,
        )?;
        let named: Vec<&PathBuf> = entries
            .iter()
            .filter(|e| {
                e.is_file
                    && (pattern.is_match(&e.rel)
                        || pattern.is_match(e.rel.file_name().unwrap_or_default()))
            })
            .map(|e| &e.rel)
            .collect();
        if named.is_empty() {
            return Err(ToolError::invalid(format!(
                "no file matches `{glob}` (matched like `glob` does, under the working \
                 directory; ignored and hidden files are skipped)"
            )));
        }
        if named.len() > MAX_SCAN_FILES {
            return Err(ToolError::invalid(format!(
                "`{glob}` names {} files, over the {MAX_SCAN_FILES} a replace scans; narrow it",
                named.len()
            )));
        }
        let mut scan = Scan {
            paths: Vec::new(),
            protected: Vec::new(),
            refused: 0,
        };
        let (mut read, mut kept) = (0u64, 0u64);
        for rel in &named {
            if cancel.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            // The file the write would really touch; a link out of the
            // writable roots, or a read-only file, is left out.
            let Ok(full) = gate.check(&root.join(rel), Access::Write) else {
                scan.refused += 1;
                continue;
            };
            let rel = rel.to_string_lossy().into_owned();
            if pled_harness_risk::is_protected_read(&rel)
                || pled_harness_risk::is_protected_read(&full.to_string_lossy())
            {
                scan.protected.push(rel);
                continue;
            }
            let Some(text) = load(&full) else {
                continue;
            };
            read += text.len() as u64;
            if read > MAX_SCAN_BYTES {
                return Err(ToolError::invalid(format!(
                    "`{glob}` covers more than {} MiB of text; narrow it",
                    MAX_SCAN_BYTES >> 20
                )));
            }
            if matcher.count(&text) == 0 {
                continue;
            }
            kept += text.len() as u64;
            scan.paths.push((full, rel));
            if scan.paths.len() > MAX_GLOB_FILES {
                return Err(ToolError::invalid(format!(
                    "this replace would change more than {MAX_GLOB_FILES} files; narrow `{glob}` \
                     or the pattern"
                )));
            }
            if kept > MAX_CHANGED_BYTES {
                return Err(ToolError::invalid(format!(
                    "the files this replace would change hold more than {} MiB; narrow `{glob}`",
                    MAX_CHANGED_BYTES >> 20
                )));
            }
        }
        if scan.paths.is_empty() {
            let mut skipped = if scan.protected.is_empty() {
                String::new()
            } else {
                format!(
                    " ({} credential or secret file(s) were skipped; edit one by its path)",
                    scan.protected.len()
                )
            };
            if scan.refused > 0 {
                skipped.push_str(&format!(
                    " ({} file(s) were skipped: the sandbox does not allow writing them)",
                    scan.refused
                ));
            }
            let what = if matcher.is_regex() {
                "the pattern"
            } else {
                "old_string (exactly)"
            };
            return Err(ToolError::invalid(format!(
                "none of the {} file(s) matching `{glob}` contains {what}{skipped}",
                named.len()
            )));
        }
        Ok(scan)
    })
    .await
    .map_err(|err| ToolError::failed(format!("scan task failed: {err}")))?
}

/// A text file the locked re-read could load: regular, within the source-file
/// size limit, no NUL in the first bytes, UTF-8. Anything else is skipped.
fn load(path: &std::path::Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_SOURCE_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes[..bytes.len().min(BINARY_SNIFF_BYTES)].contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// How the scan counts matches: as the locked replace will find them.
enum Matcher {
    Literal(String),
    Regex(regex::Regex),
}

impl Matcher {
    fn new(r: Replace<'_>) -> Result<Self, ToolError> {
        if !r.regex {
            return Ok(Self::Literal(r.old.to_string()));
        }
        super::edit_regex::build_regex(r.old)
            .map(Self::Regex)
            .map_err(ToolError::invalid)
    }

    fn is_regex(&self) -> bool {
        matches!(self, Self::Regex(_))
    }

    fn count(&self, text: &str) -> usize {
        let body = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        match self {
            Self::Regex(re) => super::edit_regex::count(re, body),
            Self::Literal(old) => edit_match::find(body, old, "", dominant_crlf(body), STRICT)
                .ok()
                .flatten()
                .map_or(0, |found| found.hits.len()),
        }
    }
}

/// `path +A -R` per file, then the diffs that fit whole, then how many did not.
fn permission_detail(
    planned: &[Planned],
    diffs: &[(String, pled_harness_types::DiffStat)],
) -> String {
    let mut out = String::new();
    for (p, (_, stat)) in planned.iter().zip(diffs) {
        let _ = writeln!(out, "{} +{} -{}", p.rel, stat.added, stat.removed);
    }
    out.push('\n');
    let budget = MAX_PERMISSION_DETAIL_BYTES.saturating_sub(DETAIL_NOTE_BYTES);
    let mut shown = 0;
    for (diff, _) in diffs {
        if out.len() + diff.len() > budget {
            break;
        }
        out.push_str(diff);
        shown += 1;
    }
    if shown < diffs.len() {
        let _ = write!(
            out,
            "\n… the diffs of {} more file(s) are not shown here; every file is in the list above.",
            diffs.len() - shown
        );
    }
    cap_output_bytes(out, MAX_PERMISSION_DETAIL_BYTES).into_owned()
}

fn result_text(
    glob: &str,
    planned: &[Planned],
    unchanged: &[String],
    protected: &[String],
    notes: &[String],
    combined: &str,
) -> String {
    let total: usize = planned.iter().map(|p| p.count).sum();
    let mut out = format!(
        "Replaced {total} match(es) in {} file(s) matching `{glob}`:\n",
        planned.len()
    );
    for p in planned.iter().take(LISTED_FILES) {
        let _ = writeln!(out, "  {}: {}", p.rel, p.count);
    }
    if planned.len() > LISTED_FILES {
        let _ = writeln!(out, "  … and {} more files", planned.len() - LISTED_FILES);
    }
    if !unchanged.is_empty() {
        let _ = writeln!(
            out,
            "Left alone, their match gone by the time they were locked: {}",
            listed(unchanged)
        );
    }
    if !protected.is_empty() {
        let _ = writeln!(
            out,
            "Skipped as credential or secret files (edit one by its path to change it): {}",
            listed(protected)
        );
    }
    // One per unread or changed file: a replace over two hundred unread files
    // must not spend the output on two hundred copies of the same note.
    for note in notes.iter().take(LISTED_NOTES) {
        let _ = writeln!(out, "{note}");
    }
    if notes.len() > LISTED_NOTES {
        let _ = writeln!(
            out,
            "… and {} more ledger notes like these.",
            notes.len() - LISTED_NOTES
        );
    }
    let _ = write!(
        out,
        "The changes as applied:\n{}",
        pled_harness_types::truncate_head_tail(combined, SAMPLE_DIFF_CHARS)
    );
    out
}

fn listed(files: &[String]) -> String {
    let mut list = files
        .iter()
        .take(LISTED_FILES)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    if files.len() > LISTED_FILES {
        let _ = write!(list, ", … and {} more", files.len() - LISTED_FILES);
    }
    list
}

#[cfg(test)]
#[path = "edit_glob_tests.rs"]
mod edit_glob_tests;
