//! Symlink-safe resolution of paths that may not exist yet.
//!
//! [`resolve_path`] returns the path the OS would really touch: the longest
//! existing prefix is canonicalized (every symlink and `..` of it resolved by
//! the kernel), the missing tail is appended as is. A path that cannot be
//! resolved faithfully is an error, never a guess:
//! - `..` in the missing tail (`ok/missing/../x`): the OS would fail it, a
//!   lexical fold would turn it into `ok/x`;
//! - a dangling symlink: `open(O_CREAT)` through it creates its target, which
//!   can be anywhere.
//!
//! This is a point-in-time answer. Callers operate on the returned path, not on
//! the string they were given, to keep the window between check and use small.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    #[error("path is not absolute")]
    NotAbsolute,
    #[error("'..' after a component that does not exist")]
    ParentInMissingTail,
    #[error("{0} is a dangling symlink")]
    DanglingSymlink(PathBuf),
    #[error("cannot resolve {path}: {reason}")]
    Io { path: PathBuf, reason: String },
}

/// Canonical form of the absolute `path`, existing or not. See the module docs.
pub fn resolve_path(path: &Path) -> Result<PathBuf, PathError> {
    // A `$VAR/subdir` expansion can append `/` to a canonical `\\?\` path.
    // Verbatim Windows paths only recognize backslashes as separators.
    #[cfg(windows)]
    let native = path
        .to_str()
        .filter(|s| s.starts_with(r"\\?\") && s.contains('/'))
        .map(|s| PathBuf::from(s.replace('/', r"\")));
    #[cfg(windows)]
    let path = native.as_deref().unwrap_or(path);
    if !path.is_absolute() {
        return Err(PathError::NotAbsolute);
    }
    #[cfg(windows)]
    if path.components().any(
        |part| matches!(part, Component::Normal(name) if name.as_encoded_bytes().contains(&b':')),
    ) {
        // An NTFS stream is an alias of the protected file, not a sibling.
        return Err(PathError::Io {
            path: path.to_owned(),
            reason: "alternate data streams are not allowed".into(),
        });
    }
    let mut tail: Vec<OsString> = Vec::new();
    let mut prefix = path.to_path_buf();
    loop {
        match std::fs::canonicalize(&prefix) {
            Ok(mut canonical) => {
                canonical.extend(tail.iter().rev());
                return Ok(canonical);
            }
            Err(err) if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                if std::fs::symlink_metadata(&prefix).is_ok() {
                    return Err(PathError::DanglingSymlink(prefix));
                }
                match prefix.components().next_back() {
                    Some(Component::Normal(name)) => {
                        tail.push(name.to_owned());
                        prefix.pop();
                    }
                    Some(Component::ParentDir) => return Err(PathError::ParentInMissingTail),
                    // `/` always canonicalizes, `.` and prefixes never reach here.
                    Some(Component::RootDir | Component::CurDir | Component::Prefix(_)) | None => {
                        return Err(PathError::Io {
                            path: prefix,
                            reason: err.to_string(),
                        });
                    }
                }
            }
            Err(err) => {
                return Err(PathError::Io {
                    path: prefix,
                    reason: err.to_string(),
                });
            }
        }
    }
}

/// Component-wise containment: `path` is `root` or lies below it. With
/// `fold_case` the comparison ignores case (case-insensitive volumes).
pub fn is_within(path: &Path, root: &Path, fold_case: bool) -> bool {
    if !fold_case {
        return path.starts_with(root);
    }
    let mut path_parts = path.components();
    root.components().all(|root_part| {
        path_parts
            .next()
            .is_some_and(|part| same_component(part, root_part))
    })
}

fn same_component(a: Component<'_>, b: Component<'_>) -> bool {
    #[cfg(windows)]
    if let (Component::Prefix(a), Component::Prefix(b)) = (a, b) {
        use std::path::Prefix::{Disk, UNC, VerbatimDisk, VerbatimUNC};
        return match (a.kind(), b.kind()) {
            (Disk(x) | VerbatimDisk(x), Disk(y) | VerbatimDisk(y)) => x.eq_ignore_ascii_case(&y),
            (UNC(s, t) | VerbatimUNC(s, t), UNC(u, v) | VerbatimUNC(u, v)) => {
                same_name(s, u) && same_name(t, v)
            }
            _ => a == b,
        };
    }
    same_name(a.as_os_str(), b.as_os_str())
}

fn same_name(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    a.eq_ignore_ascii_case(b)
        || (!(a.is_ascii() && b.is_ascii())
            && a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase())
}

#[cfg(test)]
#[path = "fsresolve_tests.rs"]
mod fsresolve_tests;
