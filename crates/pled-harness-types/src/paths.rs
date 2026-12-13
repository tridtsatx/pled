//! Path forms as people and models write them, made comparable.
//!
//! Windows paths arrive in several shapes: `C:\dir\a.rs`, `c:/dir/a.rs`, the
//! extended-length `\\?\C:\dir\a.rs`, and MSYS/Git-Bash `/c/dir/a.rs`. NTFS is
//! case-insensitive, so two spellings of one path must key the same map entry;
//! the spelling the caller gave is kept for display.
//!
//! These helpers are pure text work: `is_windows` is a parameter (from
//! `cfg!(windows)`) so the Windows rules are tested on every OS.

use std::borrow::Cow;
use std::path::Path;

/// Whether `path` is absolute in a form a model writes: Unix `/x`, Windows
/// `C:\x`, `C:/x`, `\\server\share`, and MSYS `/c/x` (only when `is_windows`).
pub fn is_model_absolute(path: &str, is_windows: bool) -> bool {
    if !is_windows {
        return path.starts_with('/');
    }
    if is_msys_drive(path) {
        return true;
    }
    let bytes = path.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return matches!(bytes[2], b'\\' | b'/');
    }
    path.starts_with('/') || path.starts_with("\\\\")
}

/// `/c/...` (a drive letter, then a separator): the MSYS form of `C:\...`.
fn is_msys_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b'/'
}

/// The path with `/` turned into `\` and a MSYS drive form rewritten to `C:\`
/// (only when `is_windows`; otherwise returned as written).
pub fn model_to_native(path: &str, is_windows: bool) -> String {
    if !is_windows {
        return path.to_string();
    }
    let path = if is_msys_drive(path) {
        let mut drive = String::with_capacity(path.len() - 1);
        drive.push(path.as_bytes()[1] as char);
        drive.push(':');
        drive.push_str(&path[2..]);
        drive
    } else {
        path.to_string()
    };
    path.replace('/', "\\")
}

/// The key two spellings of one file share: on Windows, separators unified, a
/// verbatim prefix dropped, a MSYS drive form rewritten, and case folded. On
/// other systems the path as written. `is_windows` comes from `cfg!(windows)`.
pub fn path_key(path: &str, is_windows: bool) -> Cow<'_, str> {
    if !is_windows {
        return Cow::Borrowed(path);
    }
    let native = strip_verbatim(model_to_native(path, true));
    Cow::Owned(native.to_lowercase())
}

/// `path` as a model wrote it, resolved against `cwd`. On Windows a MSYS `/c/...` or a
/// `C:/...` path is a drive path and separators become native; elsewhere `cwd.join(path)`.
pub fn resolve_model_path(cwd: &Path, path: &str, is_windows: bool) -> std::path::PathBuf {
    if !is_windows {
        return cwd.join(path);
    }
    let native = model_to_native(path, true);
    if is_model_absolute(path, true) {
        std::path::PathBuf::from(native)
    } else {
        cwd.join(native)
    }
}

/// `\\?\C:\x` → `C:\x`, `\\?\UNC\server\share\x` → `\\server\share\x` (what
/// `canonicalize` returns on Windows but tools and models do not expect).
pub fn strip_verbatim(path: String) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    match path.strip_prefix(r"\\?\") {
        Some(rest) => rest.to_string(),
        None => path,
    }
}

/// [`path_key`] for a `Path`.
pub fn path_key_of(path: &Path, is_windows: bool) -> std::path::PathBuf {
    match path_key(&path.to_string_lossy(), is_windows) {
        Cow::Borrowed(_) => path.to_path_buf(),
        Cow::Owned(key) => std::path::PathBuf::from(key),
    }
}

#[cfg(test)]
#[path = "paths_tests.rs"]
mod paths_tests;
