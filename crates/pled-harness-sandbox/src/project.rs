//! `<project>/.pled/sandbox.toml`: the repository's own request to the sandbox.
//!
//! ```toml
//! # Narrowing: applied without asking.
//! deny_read  = ["secrets", "~/other-project"]
//! deny_write = ["docs/generated"]      # readable, but read-only
//!
//! # Widening: requires approval of this file content and the resolved grants.
//! allow_read    = ["../shared-assets"]
//! allow_write   = ["../sibling-crate"]
//! network_allow = ["crates.io", "*.github.com"]
//! ```
//!
//! The file is untrusted input. It is read at most [`MAX_PROJECT_FILE_BYTES`],
//! must be a regular file (never a symlink), may not use environment variables
//! and rejects unknown keys, so a typo is a visible error rather than a silently
//! dropped restriction. Parse errors carry a line number and the parser's message,
//! never a source excerpt.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};

/// Location of the project file, relative to the project root.
pub const PROJECT_FILE_REL: &str = ".pled/sandbox.toml";
/// Larger files are refused: no real policy needs more.
pub const MAX_PROJECT_FILE_BYTES: u64 = 64 * 1024;

/// The entries of `.pled/sandbox.toml`, unvalidated.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectRules {
    /// Narrowing: unreadable and unwritable.
    pub deny_read: Vec<String>,
    /// Narrowing: read-only.
    pub deny_write: Vec<String>,
    /// Widening (needs consent): visible read-only in `strict` mode.
    pub allow_read: Vec<String>,
    /// Widening (needs consent): writable.
    pub allow_write: Vec<String>,
    /// Widening (needs consent): reachable hosts in `strict` + `allowlist`.
    pub network_allow: Vec<String>,
}

impl ProjectRules {
    /// Whether the file asks for anything that needs consent.
    pub fn widens(&self) -> bool {
        !(self.allow_read.is_empty()
            && self.allow_write.is_empty()
            && self.network_allow.is_empty())
    }
}

/// A parsed project file together with the hash of the bytes it was parsed from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectFile {
    pub path: PathBuf,
    /// Lowercase hex SHA-256 of the file's bytes, one input to the approval key.
    pub sha256: String,
    pub rules: ProjectRules,
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectFileError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path} is not a regular file")]
    NotRegular { path: PathBuf },
    #[error("{path} is larger than {MAX_PROJECT_FILE_BYTES} bytes")]
    TooLarge { path: PathBuf },
    #[error("{path} is not valid UTF-8")]
    NotUtf8 { path: PathBuf },
    #[error("{path}: {message}")]
    Parse { path: PathBuf, message: String },
}

/// Read `<project_root>/.pled/sandbox.toml`; `Ok(None)` when it does not exist.
pub fn load_project_file(project_root: &Path) -> Result<Option<ProjectFile>, ProjectFileError> {
    let path = project_root.join(PROJECT_FILE_REL);
    let read_err = |source| ProjectFileError::Read {
        path: path.clone(),
        source,
    };
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_file() => {}
        Ok(_) => return Err(ProjectFileError::NotRegular { path }),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(read_err(err)),
    }
    let file = std::fs::File::open(&path).map_err(read_err)?;
    let mut bytes = Vec::new();
    file.take(MAX_PROJECT_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(read_err)?;
    parse_project_file(path, &bytes).map(Some)
}

/// Parse and hash `bytes` read from `path`. The hash covers exactly the bytes
/// that were parsed, so what the user approves is what is applied.
pub fn parse_project_file(path: PathBuf, bytes: &[u8]) -> Result<ProjectFile, ProjectFileError> {
    if bytes.len() as u64 > MAX_PROJECT_FILE_BYTES {
        return Err(ProjectFileError::TooLarge { path });
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Err(ProjectFileError::NotUtf8 { path });
    };
    let rules = toml::from_str::<ProjectRules>(text).map_err(|err| ProjectFileError::Parse {
        path: path.clone(),
        // `message()` has no source excerpt; the file's text never reaches a log.
        message: match err.span() {
            Some(span) => format!(
                "line {}: {}",
                bytes[..span.start.min(bytes.len())]
                    .iter()
                    .filter(|byte| **byte == b'\n')
                    .count()
                    + 1,
                err.message()
            ),
            None => err.message().to_owned(),
        },
    })?;
    Ok(ProjectFile {
        path,
        sha256: format!("{:x}", Sha256::digest(bytes)),
        rules,
    })
}

#[cfg(test)]
#[path = "project_tests.rs"]
mod project_tests;
