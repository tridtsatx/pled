//! The user's approvals of project sandbox files.
//!
//! A repository's `.pled/sandbox.toml` may ask for wider access
//! (`allow_write`, ...). That is applied only while an approval exists for the
//! same project root, file content and resolved grants. Old file-only hashes
//! cannot match the new key; the next approval replaces that project's entry.
//!
//! Stored in `Paths::sandbox_consent_file()` (state dir). Only the daemon
//! writes it, on the user's explicit action (Settings or the once-per-project
//! prompt); the sandbox keeps it write-protected (`ResolveEnv::own_protected_files`).
//! A missing file is an empty store; an unreadable one is an error the caller
//! treats as "nothing approved".

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Approvals kept; approving more evicts the oldest.
pub const MAX_APPROVALS: usize = 256;

/// One approved request per project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    /// Canonical project root.
    pub project: PathBuf,
    /// Lowercase hex SHA-256 of the approved request.
    pub sha256: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsentStore {
    /// Oldest first.
    #[serde(default)]
    approved: Vec<Approval>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConsentError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot write {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("invalid consent file {path}: {message}")]
    Parse { path: PathBuf, message: String },
}

impl ConsentStore {
    /// Bind the decision to the exact snapshot the resolver will apply. A
    /// second traversal of the filesystem could observe different symlinks.
    pub fn approval_key(
        root: &Path,
        file_sha256: &str,
        allow_read: &[PathBuf],
        allow_write: &[PathBuf],
        network_allow: &[String],
    ) -> String {
        let mut hash = Sha256::new();
        hash.update(b"pled:sandbox:consent:v2\0");
        hash.update(file_sha256);
        // Neither paths nor validated domains contain NUL. Empty entries
        // are invalid, so an extra NUL unambiguously separates the lists.
        hash.update(root.as_os_str().as_encoded_bytes());
        hash.update([0]);
        for paths in [allow_read, allow_write] {
            for path in paths {
                hash.update(path.as_os_str().as_encoded_bytes());
                hash.update([0]);
            }
            hash.update([0]);
        }
        for domain in network_allow {
            hash.update(domain);
            hash.update([0]);
        }
        format!("{:x}", hash.finalize())
    }

    /// Load the store; a missing file is empty.
    pub fn load(path: &Path) -> Result<Self, ConsentError> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => {
                return Err(ConsentError::Read {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };
        let mut store: Self = toml::from_str(&text).map_err(|err| ConsentError::Parse {
            path: path.to_path_buf(),
            message: err.message().to_owned(),
        })?;
        let excess = store.approved.len().saturating_sub(MAX_APPROVALS);
        store.approved.drain(..excess);
        Ok(store)
    }

    /// Write the store atomically (temp file in the same dir, then rename), mode 0600.
    pub fn save(&self, path: &Path) -> Result<(), ConsentError> {
        let write_err = |source| ConsentError::Write {
            path: path.to_path_buf(),
            source,
        };
        let text = toml::to_string_pretty(self).map_err(|err| ConsentError::Parse {
            path: path.to_path_buf(),
            message: err.to_string(),
        })?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(write_err)?;
        }
        let tmp = path.with_extension("toml.tmp");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp).map_err(write_err)?;
        file.write_all(text.as_bytes()).map_err(write_err)?;
        file.sync_all().map_err(write_err)?;
        std::fs::rename(&tmp, path).map_err(write_err)
    }

    /// Whether `project` (canonical root) is approved with exactly this key.
    pub fn is_approved(&self, project: &Path, sha256: &str) -> bool {
        self.approved
            .iter()
            .any(|a| a.project == project && a.sha256 == sha256)
    }

    /// Approve `sha256` for `project`, replacing any earlier approval.
    pub fn approve(&mut self, project: PathBuf, sha256: String) {
        self.approved.retain(|a| a.project != project);
        self.approved.push(Approval { project, sha256 });
        let excess = self.approved.len().saturating_sub(MAX_APPROVALS);
        self.approved.drain(..excess);
    }

    /// Withdraw the approval of `project`; whether there was one.
    pub fn revoke(&mut self, project: &Path) -> bool {
        let before = self.approved.len();
        self.approved.retain(|a| a.project != project);
        self.approved.len() != before
    }

    /// Every approval, oldest first (for the Settings list).
    pub fn approvals(&self) -> &[Approval] {
        &self.approved
    }
}

#[cfg(test)]
#[path = "consent_tests.rs"]
mod consent_tests;
