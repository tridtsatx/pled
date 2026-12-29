//! Persistent prompt history: `history.jsonl` under the state dir, one
//! `{ts, cwd, text}` object per line (`!cmd` lines carry the bash history).
//!
//! The composer calls [`append`] off the UI thread. The file is read
//! once at startup ([`load`]) and compacted there when it grew
//! past its caps. Several clients may append at once: every batch is one
//! `write` on an `O_APPEND` file, so lines never interleave.
//!
//! Caps: [`FILE_MAX_ENTRIES`] lines and [`FILE_MAX_BYTES`] on disk (a load
//! reads at most twice that from the file's tail), [`ENTRY_MAX_BYTES`] per
//! entry — a longer prompt (a big paste) is not persisted. A line that looks
//! like it carries a secret ([`looks_secret`]) is never written.

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

#[cfg(test)]
#[path = "history_store_tests.rs"]
mod history_store_tests;

/// Lines kept on disk after a compaction.
pub const FILE_MAX_ENTRIES: usize = 2000;
/// Bytes kept on disk after a compaction.
pub const FILE_MAX_BYTES: usize = 1024 * 1024;
/// Longest entry that is persisted (bytes of text).
pub const ENTRY_MAX_BYTES: usize = 8 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Unix milliseconds of the submission.
    pub ts: u64,
    /// The session cwd it was submitted in — the "project".
    pub cwd: String,
    pub text: String,
}

/// Whether `text` may be written to the history file.
pub fn persistable(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= ENTRY_MAX_BYTES && !looks_secret(text)
}

/// Append `texts` (oldest first) submitted in `cwd` at `ts`. Entries that are
/// not [`persistable`] are dropped here, so no caller can write one.
pub fn append(path: &Path, cwd: &Path, ts: u64, texts: &[String]) -> io::Result<()> {
    let cwd = cwd.to_string_lossy();
    let mut buf = Vec::new();
    for text in texts.iter().filter(|t| persistable(t)) {
        let entry = Entry {
            ts,
            cwd: cwd.to_string(),
            text: text.clone(),
        };
        serde_json::to_writer(&mut buf, &entry).map_err(io::Error::other)?;
        buf.push(b'\n');
    }
    if buf.is_empty() {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Prompts are private even when they hold no secret.
        options.mode(0o600);
    }
    // One write per batch: concurrent clients' lines never interleave.
    options.open(path)?.write_all(&buf)
}

/// The prompt history for a client starting in `cwd`, oldest first, at most
/// `cap` distinct texts: the newest entries from other projects first, then
/// this project's — so ↑ walks this project's history before the global
/// fallback. Compacts the file when it is past its caps. A missing or
/// unreadable file is an empty history.
pub fn load(path: &Path, cwd: &Path, cap: usize) -> Vec<String> {
    let kept = read_entries_newest_first(path, true);
    let cwd = cwd.to_string_lossy();
    let (project, global) = select_entries(&kept, &cwd, cap);
    global
        .into_iter()
        .rev()
        .chain(project.into_iter().rev())
        .map(|e| e.text.clone())
        .collect()
}

/// Recent prompt history entries for fuzzy search, newest first, bounded by
/// `cap` and deduplicated by text (keeping the newest occurrence, prioritizing
/// entries from `cwd` before other projects). Read-only: does not compact on
/// disk. A missing or unreadable file returns an empty list.
pub fn load_entries(path: &Path, cwd: &Path, cap: usize) -> Vec<Entry> {
    let kept = read_entries_newest_first(path, false);
    let cwd = cwd.to_string_lossy();
    let (project, global) = select_entries(&kept, &cwd, cap);
    project.into_iter().chain(global).cloned().collect()
}

fn read_entries_newest_first(path: &Path, compact: bool) -> Vec<Entry> {
    let (entries, oversized) = match read_tail(path) {
        Ok(read) => read,
        Err(err) => {
            if err.kind() != io::ErrorKind::NotFound {
                log::warn!("history: cannot read {}: {err}", path.display());
            }
            return Vec::new();
        }
    };
    let kept = newest_unique(entries.iter().rev());
    if compact
        && (oversized || entries.len() > FILE_MAX_ENTRIES)
        && let Err(err) = rewrite(path, kept.iter().rev())
    {
        log::warn!("history: compaction of {} failed: {err}", path.display());
    }
    kept
}

/// Partition newest-first unique entries into `(project, global)` lists,
/// deduplicated by `text` and bounded together by `cap`.
fn select_entries<'e>(
    kept: &'e [Entry],
    cwd: &str,
    cap: usize,
) -> (Vec<&'e Entry>, Vec<&'e Entry>) {
    if cap == 0 {
        return (Vec::new(), Vec::new());
    }
    let mut seen: HashSet<&str> = HashSet::new();
    let mut project: Vec<&'e Entry> = Vec::new();
    for entry in kept.iter().filter(|e| e.cwd == cwd) {
        if project.len() == cap {
            break;
        }
        if seen.insert(entry.text.as_str()) {
            project.push(entry);
        }
    }
    let mut global: Vec<&'e Entry> = Vec::new();
    for entry in kept.iter().filter(|e| e.cwd != cwd) {
        if project.len() + global.len() == cap {
            break;
        }
        if seen.insert(entry.text.as_str()) {
            global.push(entry);
        }
    }
    (project, global)
}

/// Parse the file's last `2 × FILE_MAX_BYTES` (oldest first). The flag is
/// true when the file is past [`FILE_MAX_BYTES`] and needs a compaction.
fn read_tail(path: &Path) -> io::Result<(Vec<Entry>, bool)> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let window = 2 * FILE_MAX_BYTES as u64;
    let skip_partial = len > window;
    if skip_partial {
        file.seek(SeekFrom::Start(len - window))?;
    }
    let mut bytes = Vec::new();
    file.take(window).read_to_end(&mut bytes)?;
    let mut lines = bytes.split(|b| *b == b'\n');
    if skip_partial {
        // The window starts mid-line.
        lines.next();
    }
    let entries = lines
        .filter(|line| !line.is_empty())
        .filter_map(|line| serde_json::from_slice::<Entry>(line).ok())
        // Re-checked on the way in: an entry from an older build or a hand
        // edit does not slip past the filter.
        .filter(|e| persistable(&e.text))
        .collect();
    Ok((entries, len > FILE_MAX_BYTES as u64))
}

/// From newest to oldest: the first occurrence of each (cwd, text), until
/// [`FILE_MAX_ENTRIES`] or [`FILE_MAX_BYTES`] is reached. Newest first.
fn newest_unique<'e>(newest_first: impl Iterator<Item = &'e Entry>) -> Vec<Entry> {
    let mut seen: HashSet<(&str, &str)> = HashSet::new();
    let mut bytes = 0;
    let mut out = Vec::new();
    for entry in newest_first {
        if out.len() == FILE_MAX_ENTRIES {
            break;
        }
        if !seen.insert((entry.cwd.as_str(), entry.text.as_str())) {
            continue;
        }
        // Line size: the text plus the JSON frame around it.
        bytes += entry.text.len() + entry.cwd.len() + 40;
        if bytes > FILE_MAX_BYTES {
            break;
        }
        out.push(entry.clone());
    }
    out
}

/// Replace the file with `entries` (oldest first): temp file + rename, so a
/// crash leaves the old file, never half of the new one. Lines another
/// client appends between the read and the rename are lost — compaction is
/// rare (only past the caps) and the loss is a few history lines.
fn rewrite<'e>(path: &Path, entries: impl Iterator<Item = &'e Entry>) -> io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    {
        let mut out = io::BufWriter::new(tmp.as_file_mut());
        for entry in entries {
            serde_json::to_writer(&mut out, entry).map_err(io::Error::other)?;
            out.write_all(b"\n")?;
        }
        out.flush()?;
    }
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// Token prefixes of well-known credentials and how many token characters
/// must follow the prefix.
const TOKEN_PREFIXES: &[(&str, usize)] = &[
    ("sk-", 20),
    ("sk_live_", 16),
    ("rk_live_", 16),
    ("ghp_", 20),
    ("gho_", 20),
    ("ghu_", 20),
    ("ghs_", 20),
    ("ghr_", 20),
    ("github_pat_", 20),
    ("glpat-", 20),
    ("xoxb-", 10),
    ("xoxp-", 10),
    ("xoxa-", 10),
    ("xoxs-", 10),
    ("AKIA", 16),
    ("ASIA", 16),
    ("AIza", 30),
    ("hf_", 30),
    ("npm_", 30),
    ("pypi-", 30),
];

/// Names whose `name=value` / `name: value` / `--name value` carries a secret.
const SECRET_NAMES: &[&str] = &[
    "password",
    "passwd",
    "secret",
    "token",
    "api_key",
    "api-key",
    "apikey",
    "access_key",
    "private_key",
    "credential",
];

/// Shortest value after a secret name that counts as a secret.
const MIN_VALUE: usize = 6;

/// Whether `text` looks like it carries a credential. Conservative: a false
/// positive costs one history line, a false negative leaks a key to disk.
pub fn looks_secret(text: &str) -> bool {
    if text.contains("-----BEGIN") && text.contains("PRIVATE KEY") {
        return true;
    }
    let lower = text.to_ascii_lowercase();
    has_bearer(&lower) || has_url_password(text) || has_named_secret(&lower) || has_token(text)
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '+' | '=')
}

/// A known credential prefix, a JWT, or a long high-entropy run.
fn has_token(text: &str) -> bool {
    text.split(|c: char| !is_token_char(c)).any(|token| {
        // Per path segment: `https://ghp_…@host` starts its token after `//`.
        let prefixed = token.split('/').any(|piece| {
            TOKEN_PREFIXES.iter().any(|(prefix, min)| {
                piece.strip_prefix(prefix).is_some_and(|rest| {
                    rest.chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                        .count()
                        >= *min
                })
            })
        });
        let jwt = token.starts_with("eyJ") && token.matches('.').count() >= 2 && token.len() >= 30;
        prefixed || jwt || token.split(['/', '.']).any(high_entropy)
    })
}

/// 32+ characters mixing upper case, lower case and digits — an API key or
/// a base64 blob. Hex hashes and UUIDs have no upper case.
fn high_entropy(run: &str) -> bool {
    run.len() >= 32
        && run.chars().any(|c| c.is_ascii_uppercase())
        && run.chars().any(|c| c.is_ascii_lowercase())
        && run.chars().filter(char::is_ascii_digit).count() >= 3
}

/// `bearer <token>` / `basic <token>` (an Authorization header value).
fn has_bearer(lower: &str) -> bool {
    ["bearer ", "basic "].iter().any(|scheme| {
        lower.match_indices(scheme).any(|(at, _)| {
            let value = lower[at + scheme.len()..].trim_start();
            value.chars().take_while(|c| is_token_char(*c)).count() >= 8
        })
    })
}

/// `scheme://user:password@host`.
fn has_url_password(text: &str) -> bool {
    text.match_indices("://").any(|(at, _)| {
        let authority = text[at + 3..]
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        authority.rsplit_once('@').is_some_and(|(userinfo, _)| {
            userinfo.split_once(':').is_some_and(|(_, p)| !p.is_empty())
        })
    })
}

/// `GITHUB_TOKEN=…`, `"api_key": "…"`, `password: …`, `--token …`. `lower`
/// is ASCII-lowercased, so byte offsets match the original.
fn has_named_secret(lower: &str) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    SECRET_NAMES.iter().any(|name| {
        lower.match_indices(name).any(|(at, _)| {
            let start = lower[..at].trim_end_matches(ident).len();
            let flag = lower[start..].starts_with("--");
            let rest = lower[at..].trim_start_matches(ident);
            let rest = rest.strip_prefix(['"', '\'']).unwrap_or(rest);
            let spaced = rest.trim_start();
            let value = if let Some(v) = spaced.strip_prefix(['=', ':']) {
                v
            } else if flag && spaced.len() < rest.len() {
                spaced
            } else {
                return false;
            };
            let value = value.trim_start().trim_start_matches(['"', '\'']);
            value
                .chars()
                .take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | ',' | '}'))
                .count()
                >= MIN_VALUE
        })
    })
}
