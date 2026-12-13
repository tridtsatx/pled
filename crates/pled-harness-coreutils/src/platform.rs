//! OS differences in one place: path text, hidden files, mode bits, same-file checks.
//!
//! Conventions for every utility in this crate:
//! - Output paths use forward slashes on every OS (`C:/Users/x`, never `C:\Users\x`), like bash
//!   and Git Bash. Inputs accept both separators on Windows; the OS resolves them.
//! - File names are compared case-insensitively on Windows (NTFS is case-insensitive by
//!   default); on Unix comparison stays byte-exact.
//! - Hidden means a leading dot everywhere, plus `FILE_ATTRIBUTE_HIDDEN` on Windows.
//! - Windows has no mode bits: `file_mode` derives rwx bits from the readonly attribute and
//!   the file type, so `stat`/`ls -l` print something meaningful (`-r--r--r--` for readonly).
//! - Text lines are split on `\n` only; a trailing `\r` is kept (and stripped only where a
//!   utility documents that it matches on the logical line, e.g. `grep`).

use std::ffi::OsStr;
use std::fs::Metadata;
use std::path::Path;

#[cfg(test)]
#[path = "platform_tests.rs"]
mod platform_tests;

/// `FILE_ATTRIBUTE_HIDDEN` (Windows).
#[cfg(windows)]
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;

/// Printable form of `path`: forward slashes, no `\\?\` verbatim prefix.
pub(crate) fn display(path: &Path) -> String {
    let text = path.to_string_lossy();
    if !cfg!(windows) {
        return text.into_owned();
    }
    let text = text
        .strip_prefix(r"\\?\")
        .or_else(|| text.strip_prefix(r"\??\"))
        .unwrap_or(&text);
    text.replace('\\', "/")
}

/// Join a displayed path prefix and one name with `/` (keeps the prefix's own style).
pub(crate) fn join_display(prefix: &str, component: &str) -> String {
    if prefix.is_empty() {
        component.to_string()
    } else if prefix.ends_with(['/', '\\']) {
        format!("{prefix}{component}")
    } else {
        format!("{prefix}/{component}")
    }
}

/// Whether the directory entry `name` inside `path` is hidden.
pub(crate) fn is_hidden(path: &Path, name: &OsStr) -> bool {
    if name.to_string_lossy().starts_with('.') {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        std::fs::symlink_metadata(path)
            .map(|meta| meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0)
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

/// A handle on a file or directory that can have its times set. Unix: a write handle, else a
/// read handle (a directory cannot be opened for writing). Windows: only
/// `FILE_WRITE_ATTRIBUTES` is asked for, and `FILE_FLAG_BACKUP_SEMANTICS` lets it open a
/// directory (a plain read handle can set no times there).
pub(crate) fn open_for_times(path: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        std::fs::OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
    }
    #[cfg(not(windows))]
    {
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .or_else(|_| std::fs::File::open(path))
    }
}

/// Permission bits (0o7777 on Unix; derived from attributes on Windows).
pub(crate) fn file_mode(meta: &Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        meta.mode() & 0o7777
    }
    #[cfg(windows)]
    {
        derived_mode(meta.is_dir(), meta.permissions().readonly())
    }
}

/// The mode a file system with only a read-only attribute stands for: what `stat` and `ls -l`
/// show on Windows, and all that `chmod` can keep of a mode there.
pub(crate) fn derived_mode(is_dir: bool, readonly: bool) -> u32 {
    match (is_dir, readonly) {
        (true, true) => 0o555,
        (true, false) => 0o755,
        (false, true) => 0o444,
        (false, false) => 0o644,
    }
}

/// `ls -l`-style mode column (`drwxr-xr-x`, `-r--r--r--`, `lrwxrwxrwx`) for `meta`.
pub(crate) fn mode_string(meta: &Metadata) -> String {
    let ft = meta.file_type();
    let mut s = String::new();
    s.push(if ft.is_symlink() {
        'l'
    } else if ft.is_dir() {
        'd'
    } else if ft.is_file() {
        '-'
    } else {
        '?'
    });
    let bits = file_mode(meta);
    for shift in [6u32, 3, 0] {
        let triple = (bits >> shift) & 0o7;
        s.push(if triple & 4 != 0 { 'r' } else { '-' });
        s.push(if triple & 2 != 0 { 'w' } else { '-' });
        s.push(if triple & 1 != 0 { 'x' } else { '-' });
    }
    s
}

/// Whether two paths name the same file (case-insensitively on Windows).
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => {
            #[cfg(windows)]
            {
                x.to_string_lossy()
                    .eq_ignore_ascii_case(&y.to_string_lossy())
            }
            #[cfg(not(windows))]
            {
                x == y
            }
        }
        _ => false,
    }
}

/// Sort directory entry names the way `ls` does on this OS (case-insensitive on Windows,
/// with a byte-order tie-break so the result is deterministic).
pub(crate) fn sort_names(names: &mut [String]) {
    if cfg!(windows) {
        names.sort_by(|a, b| {
            a.to_lowercase()
                .cmp(&b.to_lowercase())
                .then_with(|| a.cmp(b))
        });
    } else {
        names.sort();
    }
}

/// Split `text` on the path separators of this OS.
pub(crate) fn separators() -> &'static [char] {
    if cfg!(windows) { &['/', '\\'] } else { &['/'] }
}
