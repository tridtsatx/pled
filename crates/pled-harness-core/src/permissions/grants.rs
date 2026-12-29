//! Per-project grants: the rules a user added with the `AllowProject` answer
//! ("allow this for the project"), kept in `project-permissions.toml` next to
//! `config.toml`, keyed by the project's real path:
//!
//! ```toml
//! [projects."/home/me/src/app"]
//! allow = ["bash:cargo clean *"]
//! ```
//!
//! The file lives in the user's config directory on purpose: a file inside
//! the repository would let a cloned project grant itself permissions. It is
//! read again on every lookup (lookups happen only where a prompt would
//! otherwise be shown), so hand edits and grants made by another session apply
//! at once, with nothing cached.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use pled_harness_config::toml;
use serde::{Deserialize, Serialize};

use super::rules::{MAX_RULES, Rule, parse_list};

pub const FILE_NAME: &str = "project-permissions.toml";
/// A larger file is not read (and not rewritten): grants are a few lines.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;

/// Serializes every read-modify-write of the file inside this process.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, thiserror::Error)]
pub enum GrantError {
    #[error("cannot access {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path} is not valid: {message}")]
    Parse { path: PathBuf, message: String },
    #[error("{path} is larger than {MAX_FILE_BYTES} bytes")]
    TooLarge { path: PathBuf },
    #[error("this project already has {MAX_RULES} grants")]
    Full,
    #[error("the grant task failed: {0}")]
    Task(String),
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct GrantsFile {
    #[serde(default)]
    projects: BTreeMap<String, ProjectGrants>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ProjectGrants {
    #[serde(default)]
    allow: Vec<String>,
}

/// The grants file and the project whose entry this session uses.
#[derive(Clone, Debug)]
pub struct Grants {
    file: PathBuf,
    project: String,
}

impl Grants {
    /// `project` should be the real (canonical) project path.
    pub fn new(file: PathBuf, project: &Path) -> Self {
        Self {
            file,
            project: project.to_string_lossy().into_owned(),
        }
    }

    /// `project-permissions.toml` next to the config file.
    pub fn default_file(config_file: &Path) -> PathBuf {
        config_file.with_file_name(FILE_NAME)
    }

    /// This project's grants. A missing file is none; an unreadable or invalid
    /// one is logged and counts as none — grants only ever allow, so failing
    /// to read them asks rather than allows.
    pub async fn load(&self) -> Vec<Rule> {
        let file = self.file.clone();
        let read = tokio::task::spawn_blocking(move || read_file(&file)).await;
        let parsed = match read {
            Ok(Ok(parsed)) => parsed,
            Ok(Err(error)) => {
                log::warn!("project grants ignored: {error}");
                return Vec::new();
            }
            Err(error) => {
                log::warn!("project grants ignored: {error}");
                return Vec::new();
            }
        };
        let Some(entry) = parsed.projects.get(&self.project) else {
            return Vec::new();
        };
        let (rules, problems) = parse_list(&entry.allow, &self.file.display().to_string());
        for problem in problems {
            log::warn!("{problem}");
        }
        rules
    }

    /// Raw stored rule strings for this project (empty when the file or project entry is absent).
    pub async fn list_raw(&self) -> Result<Vec<String>, GrantError> {
        let file = self.file.clone();
        let project = self.project.clone();
        let parsed = tokio::task::spawn_blocking(move || read_file(&file))
            .await
            .map_err(|error| GrantError::Task(error.to_string()))??;
        Ok(parsed
            .projects
            .get(&project)
            .map(|entry| entry.allow.clone())
            .unwrap_or_default())
    }

    /// Add `rule` to this project's grants (no-op when already there).
    pub async fn add(&self, rule: String) -> Result<(), GrantError> {
        let file = self.file.clone();
        let project = self.project.clone();
        tokio::task::spawn_blocking(move || add_blocking(&file, &project, rule))
            .await
            .map_err(|error| GrantError::Task(error.to_string()))?
    }

    /// Remove `rule` from this project's grants; returns `true` when an entry was removed.
    pub async fn remove(&self, rule: &str) -> Result<bool, GrantError> {
        let file = self.file.clone();
        let project = self.project.clone();
        let rule = rule.to_string();
        tokio::task::spawn_blocking(move || remove_blocking(&file, &project, &rule))
            .await
            .map_err(|error| GrantError::Task(error.to_string()))?
    }
}

fn read_file(path: &Path) -> Result<GrantsFile, GrantError> {
    let io = |source| GrantError::Io {
        path: path.to_path_buf(),
        source,
    };
    let size = match std::fs::metadata(path) {
        Ok(meta) => meta.len(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(GrantsFile::default());
        }
        Err(error) => return Err(io(error)),
    };
    if size > MAX_FILE_BYTES {
        return Err(GrantError::TooLarge {
            path: path.to_path_buf(),
        });
    }
    let text = std::fs::read_to_string(path).map_err(io)?;
    toml::from_str(&text).map_err(|error| GrantError::Parse {
        path: path.to_path_buf(),
        message: error.to_string(),
    })
}

fn add_blocking(path: &Path, project: &str, rule: String) -> Result<(), GrantError> {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    // An invalid file is refused, not overwritten: it is the user's.
    let mut parsed = read_file(path)?;
    let entry = parsed.projects.entry(project.to_string()).or_default();
    if entry.allow.contains(&rule) {
        return Ok(());
    }
    if entry.allow.len() >= MAX_RULES {
        return Err(GrantError::Full);
    }
    entry.allow.push(rule);
    write_file(path, &parsed)
}

fn remove_blocking(path: &Path, project: &str, rule: &str) -> Result<bool, GrantError> {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    if !path.exists() {
        return Ok(false);
    }
    let mut parsed = read_file(path)?;
    let Some(entry) = parsed.projects.get_mut(project) else {
        return Ok(false);
    };
    let before = entry.allow.len();
    entry.allow.retain(|existing| existing != rule);
    if entry.allow.len() == before {
        return Ok(false);
    }
    if entry.allow.is_empty() {
        parsed.projects.remove(project);
    }
    write_file(path, &parsed)?;
    Ok(true)
}

fn write_file(path: &Path, parsed: &GrantsFile) -> Result<(), GrantError> {
    let text = toml::to_string_pretty(parsed).map_err(|error| GrantError::Parse {
        path: path.to_path_buf(),
        message: error.to_string(),
    })?;
    let io = |source| GrantError::Io {
        path: path.to_path_buf(),
        source,
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    // Temp file + rename: a crash mid-write leaves the old grants intact.
    let temp = path.with_file_name(format!(".{FILE_NAME}.{}.tmp", std::process::id()));
    std::fs::write(&temp, text).map_err(io)?;
    std::fs::rename(&temp, path).map_err(|error| {
        let _ = std::fs::remove_file(&temp);
        io(error)
    })
}

#[cfg(test)]
#[path = "grants_tests.rs"]
mod grants_tests;
