//! The two names of an uploaded file.
//!
//! * [`display_name`]: what the sender called it, cleaned of everything that can lie about it —
//!   control characters, invisible format and separator characters (a right-to-left override,
//!   U+202E, in `invoice<U+202E>fdp.exe` makes it read as `invoiceexe.pdf` on screen). It goes
//!   into the reference line and the chip, escaped there once more.
//! * [`stored_name`]: the file name of the copy on disk, which the model puts into shell
//!   commands and a person into a file manager. It is derived from the display name and
//!   restricted to `[A-Za-z0-9._-]`: no shell metacharacter, quote, space, newline or
//!   non-ASCII character, no leading `-` (an option) or `.` (a hidden file), no Windows
//!   reserved device name, and the extension survives a shortened stem.

use pled_harness_types::{UPLOAD_NAME_MAX_BYTES, is_invisible_format};

#[cfg(test)]
#[path = "names_tests.rs"]
mod names_tests;

/// Longest extension kept apart from the stem (a longer "extension" is part of the stem).
const EXTENSION_MAX: usize = 16;

/// Names Windows opens as a device whatever the extension (`NUL.txt` is `NUL`).
const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];

/// `raw` as a name to show: its last path component, control characters as `_`, invisible
/// format and separator characters dropped, at most [`UPLOAD_NAME_MAX_BYTES`] bytes (a
/// shortened name keeps its extension). `file` when nothing is left.
pub fn display_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let name: String = base
        .chars()
        .filter(|c| !is_invisible_format(*c))
        .map(|c| if c.is_control() { '_' } else { c })
        .collect();
    let name = shorten(name.trim(), UPLOAD_NAME_MAX_BYTES);
    let name = name.trim_end();
    if name.is_empty() || name.chars().all(|c| c == '.') {
        return "file".to_owned();
    }
    name.to_owned()
}

/// `name` cut to at most `max` bytes from the middle of its stem, so a short extension stays.
fn shorten(name: &str, max: usize) -> String {
    if name.len() <= max {
        return name.to_owned();
    }
    let tail_at = name
        .rfind('.')
        .filter(|at| *at > 0 && name.len() - at <= EXTENSION_MAX + 1)
        .unwrap_or(name.len());
    let (head, tail) = name.split_at(tail_at);
    let mut head = head.to_owned();
    while head.len() + tail.len() > max {
        head.pop();
    }
    head + tail
}

/// The file name the copy of an upload called `raw` gets on disk (see the module docs).
pub fn stored_name(raw: &str) -> String {
    let shown = display_name(raw);
    let safe: String = shown
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let (stem, ext) = match safe.rsplit_once('.') {
        Some((stem, ext))
            if !stem.is_empty()
                && !ext.is_empty()
                && ext.len() <= EXTENSION_MAX
                && ext.chars().any(|c| c.is_ascii_alphanumeric()) =>
        {
            (stem, Some(ext))
        }
        _ => (safe.as_str(), None),
    };
    // Room for the extension and for the `_` a reserved name may get in front.
    let room = UPLOAD_NAME_MAX_BYTES
        .saturating_sub(ext.map_or(0, |ext| ext.len() + 1))
        .saturating_sub(1);
    let mut stem: String = stem
        .trim_start_matches(['-', '.'])
        .chars()
        .take(room)
        .collect();
    // Cutting the stem short may leave dots at its end (Windows drops them from a name).
    stem.truncate(stem.trim_end_matches('.').len());
    if stem.is_empty() {
        stem = "file".to_owned();
    }
    if is_reserved(&stem) {
        stem.insert(0, '_');
    }
    match ext {
        Some(ext) => format!("{stem}.{ext}"),
        None => stem,
    }
}

/// `CON`, `PRN`, `AUX`, `NUL`, `COM1`-`COM9`, `LPT1`-`LPT9` before the first dot, in any case.
fn is_reserved(stem: &str) -> bool {
    let first = stem.split('.').next().unwrap_or("").to_ascii_lowercase();
    if RESERVED.contains(&first.as_str()) {
        return true;
    }
    let numbered = |prefix: &str| {
        first
            .strip_prefix(prefix)
            .is_some_and(|digit| matches!(digit.as_bytes(), [b'1'..=b'9']))
    };
    numbered("com") || numbered("lpt")
}
