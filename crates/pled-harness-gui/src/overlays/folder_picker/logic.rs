//! Pure decisions of the built-in folder picker: splitting the typed path, resolving it to a
//! directory, reading that directory (capped), filtering it by the last segment, and what
//! Tab / Enter do on a row. No GPUI types.

use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use super::super::common::fuzzy_match_ranges;

/// Entries read from one directory at most; the rest is not listed.
pub const MAX_DIR_ENTRIES: usize = 2000;

/// One name in the listed directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntryItem {
    pub name: String,
    pub is_dir: bool,
}

/// A directory read: folders first, then files, each case-insensitively by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DirListing {
    pub entries: Vec<DirEntryItem>,
    /// More than [`MAX_DIR_ENTRIES`] names existed; the rest is not listed.
    pub truncated: bool,
}

/// Reads up to `cap` entries of `dir` (blocking: call off the UI thread).
pub fn read_dir_capped(dir: &Path, cap: usize) -> std::io::Result<DirListing> {
    let mut entries = Vec::new();
    let mut truncated = false;
    for entry in std::fs::read_dir(dir)?.flatten() {
        if entries.len() >= cap {
            truncated = true;
            break;
        }
        let is_dir = entry.file_type().is_ok_and(|ft| {
            ft.is_dir()
                || (ft.is_symlink() && std::fs::metadata(entry.path()).is_ok_and(|m| m.is_dir()))
        });
        entries.push(DirEntryItem {
            name: entry.file_name().to_string_lossy().into_owned(),
            is_dir,
        });
    }
    entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase()));
    Ok(DirListing { entries, truncated })
}

/// Splits typed text into the directory part (through the last `/`) and the segment being
/// typed. A lone `~` is the home directory itself.
pub fn split_typed(text: &str) -> (&str, &str) {
    if text == "~" {
        return ("~/", "");
    }
    match text.rfind('/') {
        Some(idx) => text.split_at(idx + 1),
        None => ("", text),
    }
}

/// The directory a typed directory part names: `~` expands to `home`, a relative part is
/// taken from `base`, and `.`/`..` are folded lexically.
pub fn resolve_dir(dir_part: &str, base: &Path, home: Option<&Path>) -> PathBuf {
    let home_rel = (dir_part == "~" || dir_part.starts_with("~/"))
        .then(|| home.map(|h| h.join(dir_part[1..].trim_start_matches('/'))))
        .flatten();
    // `/x` is absolute on every platform, Windows included (where `Path` alone would take it
    // as rootless and join it under `base`); `C:\x` is absolute by itself.
    let unix_absolute = dir_part.starts_with('/');
    let joined = match home_rel {
        Some(path) => path,
        None if unix_absolute => PathBuf::from(dir_part),
        None => base.join(dir_part),
    };
    let mut clean = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => {}
            other => clean.push(other.as_os_str()),
        }
    }
    clean
}

/// One listed name that passed the filter, with the byte ranges of the typed letters in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub index: usize,
    pub highlights: Vec<Range<usize>>,
}

/// Entries matching `segment`: dot-entries only when the segment starts with `.` (and then
/// only those); with a segment: exact-case prefix matches first, then case-insensitive
/// prefix matches (each folders first, then shorter, then alphabetical), then fuzzy matches
/// best first.
pub fn filter_entries(entries: &[DirEntryItem], segment: &str) -> Vec<Match> {
    // A segment starting with `.` asks for dotfiles (and only them); any other segment
    // never lists them.
    let dot_query = segment.starts_with('.');
    let visible = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.name.starts_with('.') == dot_query);
    if segment.is_empty() {
        return visible
            .map(|(index, _)| Match {
                index,
                highlights: Vec::new(),
            })
            .collect();
    }
    let needle = segment.to_lowercase();
    let typed_chars = segment.chars().count();
    let mut prefix = Vec::new();
    let mut fuzzy = Vec::new();
    for (index, entry) in visible {
        if entry.name.to_lowercase().starts_with(&needle) {
            let end = entry
                .name
                .char_indices()
                .nth(typed_chars)
                .map_or(entry.name.len(), |(i, _)| i);
            let exact_case = entry.name.starts_with(segment);
            let key = (
                !exact_case,
                !entry.is_dir,
                entry.name.chars().count(),
                entry.name.to_lowercase(),
            );
            prefix.push((
                key,
                Match {
                    index,
                    highlights: std::iter::once(0..end).collect(),
                },
            ));
        } else if let Some((score, highlights)) = fuzzy_match_ranges(segment, &entry.name) {
            fuzzy.push((score, Match { index, highlights }));
        }
    }
    prefix.sort_by(|a, b| a.0.cmp(&b.0));
    fuzzy.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    prefix
        .into_iter()
        .map(|(_, m)| m)
        .chain(fuzzy.into_iter().map(|(_, m)| m))
        .collect()
}

/// Row 0 is "open this directory"; with a typed segment and at least one match the first
/// match is preselected so Tab and Enter act on it.
pub fn default_selection(segment: &str, match_count: usize) -> usize {
    usize::from(!segment.is_empty() && match_count > 0)
}

/// The input text after completing `entry` under `dir_part`; folders end in `/`.
pub fn completion_text(dir_part: &str, entry: &DirEntryItem) -> String {
    let slash = if entry.is_dir { "/" } else { "" };
    format!("{dir_part}{}{slash}", entry.name)
}

/// What Enter (or a click) does on a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Activation {
    /// Open this directory as the session's folder.
    Open(PathBuf),
    /// Descend: replace the input text with this one (ends in `/`).
    Drill(String),
    /// A file row: nothing to do.
    Nothing,
}

/// Enter on row `selected` (0 = the directory itself, `n` = `matches[n - 1]`).
pub fn activation(
    selected: usize,
    dir: &Path,
    dir_part: &str,
    entries: &[DirEntryItem],
    matches: &[Match],
) -> Activation {
    let Some(m) = selected.checked_sub(1).and_then(|i| matches.get(i)) else {
        return if selected == 0 {
            Activation::Open(dir.to_path_buf())
        } else {
            Activation::Nothing
        };
    };
    match entries.get(m.index) {
        Some(entry) if entry.is_dir => Activation::Drill(completion_text(dir_part, entry)),
        Some(_) | None => Activation::Nothing,
    }
}

/// Tab: the text completing the selected match, else the first match; `None` when nothing
/// matches.
pub fn tab_completion(
    selected: usize,
    dir_part: &str,
    entries: &[DirEntryItem],
    matches: &[Match],
) -> Option<String> {
    let pick = selected
        .checked_sub(1)
        .and_then(|i| matches.get(i))
        .or(matches.first())?;
    entries
        .get(pick.index)
        .map(|e| completion_text(dir_part, e))
}

/// The directory `text` is initially filled with: the session folder with a trailing `/`.
pub fn initial_text(dir: &Path) -> String {
    let mut text = dir.to_string_lossy().into_owned();
    if !text.ends_with('/') {
        text.push('/');
    }
    text
}

/// Recent folders offered for a remote host, at most.
pub const MAX_HOST_FOLDERS: usize = 50;

/// The folders of a remote host's sessions, newest first, each once (at most
/// [`MAX_HOST_FOLDERS`]): the picker's rows there, since the host's disk cannot be listed.
pub fn host_folders(cwds: impl IntoIterator<Item = PathBuf>) -> Vec<DirEntryItem> {
    let mut seen = std::collections::HashSet::new();
    cwds.into_iter()
        .filter(|cwd| seen.insert(cwd.clone()))
        .take(MAX_HOST_FOLDERS)
        .map(|cwd| DirEntryItem {
            name: cwd.to_string_lossy().into_owned(),
            is_dir: true,
        })
        .collect()
}

/// The folder a path typed for a remote host names: absolute, `.`/`..` folded. `None` for a
/// relative path or `~`: the host's home and working directory are not known here.
pub fn host_path(typed: &str) -> Option<PathBuf> {
    let typed = typed.trim();
    typed
        .starts_with('/')
        .then(|| resolve_dir(typed, Path::new("/"), None))
}

/// Enter on row `selected` of a remote host's picker (0 = the typed path, `n` =
/// `matches[n - 1]`, a recent folder, opened as it is).
pub fn host_activation(
    selected: usize,
    typed: &str,
    entries: &[DirEntryItem],
    matches: &[Match],
) -> Activation {
    let picked = selected
        .checked_sub(1)
        .and_then(|i| matches.get(i))
        .and_then(|m| entries.get(m.index));
    match picked {
        Some(entry) => Activation::Open(PathBuf::from(&entry.name)),
        None if selected == 0 => host_path(typed).map_or(Activation::Nothing, Activation::Open),
        None => Activation::Nothing,
    }
}
