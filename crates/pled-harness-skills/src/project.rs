//! `<project>/.pled/skills.toml`: which skills a project pins or disables.
//!
//! ```toml
//! pin = ["deploy", "review"]    # listed in the prompt for this project
//! disable = ["legacy-release"]  # hidden here: not listed, not searchable, not loadable
//! ```
//!
//! The file is the repository's own input, so it can only narrow or
//! reorder what the user already has, and needs no approval for that (like
//! `.pled/rules` and `.pled/agents`): it cannot enable a skill the user
//! disabled in `[skills] disabled`, cannot lift the listing budget and cannot
//! add a directory. Its pins list after the user's and share their token
//! budget. Anything outside the keys above, or an oversized file, rejects the
//! whole file with a warning rather than half-applying it.

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// The file, relative to the project root.
pub const PROJECT_FILE_REL: &str = ".pled/skills.toml";

/// Largest file read.
const FILE_MAX_BYTES: u64 = 16 * 1024;
/// Names accepted per list, and the length of one.
const LIST_MAX: usize = 64;
const NAME_MAX_CHARS: usize = 100;

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectSkills {
    pub pin: Vec<String>,
    pub disable: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectSkillsError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path} is larger than {FILE_MAX_BYTES} bytes")]
    TooLarge { path: PathBuf },
    #[error("invalid {path}: {message}")]
    Parse { path: PathBuf, message: String },
    #[error("invalid {path}: at most {LIST_MAX} names of {NAME_MAX_CHARS} characters per list")]
    Bounds { path: PathBuf },
}

impl ProjectSkills {
    /// `<project>/.pled/skills.toml`.
    pub fn path(project: &Path) -> PathBuf {
        project.join(PROJECT_FILE_REL)
    }

    /// The project's file; `Ok(None)` when there is none.
    pub fn read(project: &Path) -> Result<Option<Self>, ProjectSkillsError> {
        let path = Self::path(project);
        let meta = match std::fs::metadata(&path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(ProjectSkillsError::Read { path, source }),
        };
        if meta.len() > FILE_MAX_BYTES {
            return Err(ProjectSkillsError::TooLarge { path });
        }
        let text = std::fs::read_to_string(&path).map_err(|source| ProjectSkillsError::Read {
            path: path.clone(),
            source,
        })?;
        Self::parse(&text, &path).map(Some)
    }

    pub(crate) fn parse(text: &str, path: &Path) -> Result<Self, ProjectSkillsError> {
        let parsed: Self = toml::from_str(text).map_err(|err| ProjectSkillsError::Parse {
            path: path.to_path_buf(),
            message: err.message().to_owned(),
        })?;
        let too_big = |list: &[String]| {
            list.len() > LIST_MAX || list.iter().any(|n| n.chars().count() > NAME_MAX_CHARS)
        };
        if too_big(&parsed.pin) || too_big(&parsed.disable) {
            return Err(ProjectSkillsError::Bounds {
                path: path.to_path_buf(),
            });
        }
        Ok(parsed)
    }
}
