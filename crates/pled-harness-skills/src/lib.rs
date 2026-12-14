//! Skills subsystem: markdown skills in Claude Code style (`<dir>/*/SKILL.md`).
//!
//! Parses `name:` and `description:` out of YAML frontmatter without external YAML dependencies.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

use std::collections::{BTreeSet, HashSet};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

mod bundled;
mod listing;
mod overlay;
mod project;
mod search;
pub mod sections;
mod usage;
mod view;

pub use listing::{ListedSkill, ListingLimits, SkillListing};
pub use overlay::{SkillOverlay, project_skill_dirs};
pub use project::{PROJECT_FILE_REL, ProjectSkills, ProjectSkillsError};
pub use search::{SEARCH_MAX_LIMIT, SkillHit};
pub use usage::USAGE_MAX_ENTRIES;
pub use view::LoadLimits;

/// Cover the largest configurable body (10,000,000 bytes) plus front matter.
const SKILL_FILE_MAX_BYTES: u64 = 10 * 1024 * 1024;

fn read_skill(path: &Path) -> io::Result<String> {
    let file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let too_large = || {
        io::Error::new(
            io::ErrorKind::FileTooLarge,
            format!("SKILL.md exceeds {SKILL_FILE_MAX_BYTES} bytes"),
        )
    };
    if len > SKILL_FILE_MAX_BYTES {
        return Err(too_large());
    }
    // A file can grow after stat, or report a length of zero despite having data.
    let mut text = String::with_capacity(len as usize);
    file.take(SKILL_FILE_MAX_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > SKILL_FILE_MAX_BYTES {
        return Err(too_large());
    }
    Ok(text)
}

/// Headings of one skill kept for search, and their length.
const SEARCH_HEADINGS_MAX: usize = 24;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub dir: PathBuf,
    pub path: PathBuf,
    /// The body's headings (capped), searched next to name and description.
    pub headings: Vec<String>,
    /// Present for built-in skills embedded in the binary (`SkillRegistry::bundled`).
    pub(crate) embedded: Option<&'static str>,
}

impl Skill {
    /// Whether this skill ships embedded in the binary rather than on disk.
    pub fn is_bundled(&self) -> bool {
        self.embedded.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkillRegistry {
    skills: Vec<Skill>,
    /// What `load` warned about, rendered, so a client can be told later.
    warnings: Vec<String>,
    /// Names the prompt lists first: the user's global pins, then a project's.
    pinned: Vec<String>,
    /// Names the user disabled globally. Authoritative: a project skill of the
    /// same name stays hidden too, and no project file can lift it.
    disabled: BTreeSet<String>,
    /// Where loads are counted (`usage`), when this registry is the daemon's.
    usage_path: Option<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
pub enum SkillWarning {
    #[error("failed to read skill file at {path}: {source}")]
    ReadFailed {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to read directory at {path}: {source}")]
    DirReadFailed {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum SkillError {
    #[error("unknown skill '{name}', available skills: {available}")]
    NotFound { name: String, available: String },
    #[error("skill '{name}' has no section '{section}'; sections: {available}")]
    SectionNotFound {
        name: String,
        section: String,
        available: String,
    },
    #[error("failed to read skill '{name}' at {path}: {source}")]
    Io {
        name: String,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

impl SkillRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Load skills from `<dir>/*/SKILL.md` across the given root directories.
    ///
    /// Skills are deduped by name (first encountered wins) and sorted by name.
    /// Unreadable files or directories return warnings, never panicking.
    pub fn load(dirs: &[PathBuf]) -> (Self, Vec<SkillWarning>) {
        let mut warnings = Vec::new();
        let mut discovered = Vec::new();

        for root in dirs {
            let entries = match std::fs::read_dir(root) {
                Ok(rd) => rd,
                Err(err) => {
                    if err.kind() != std::io::ErrorKind::NotFound {
                        warnings.push(SkillWarning::DirReadFailed {
                            path: root.clone(),
                            source: err,
                        });
                    }
                    continue;
                }
            };

            let mut child_dirs = Vec::new();
            for entry_res in entries {
                let entry = match entry_res {
                    Ok(e) => e,
                    Err(err) => {
                        warnings.push(SkillWarning::DirReadFailed {
                            path: root.clone(),
                            source: err,
                        });
                        continue;
                    }
                };
                let path = entry.path();
                if path.is_dir() {
                    child_dirs.push(path);
                }
            }
            child_dirs.sort();

            for dir in child_dirs {
                let skill_path = dir.join("SKILL.md");
                if !skill_path.is_file() {
                    continue;
                }

                let content = match read_skill(&skill_path) {
                    Ok(c) => c,
                    Err(err) => {
                        warnings.push(SkillWarning::ReadFailed {
                            path: skill_path,
                            source: err,
                        });
                        continue;
                    }
                };

                let dir_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default();

                let (name, description, body) = parse_frontmatter(&content, dir_name);
                // Metadata reaches the system prompt (listing) and tool results (search):
                // clean it once, here. The name is a key the model passes back, so it is
                // only neutralized; the description is scanned and may carry a flag prefix.
                let headings = sections::sections(body)
                    .into_iter()
                    .take(SEARCH_HEADINGS_MAX)
                    .map(|s| {
                        pled_harness_scan::neutralize(&s.heading)
                            .chars()
                            .take(sections::HEADING_MAX_CHARS)
                            .collect()
                    })
                    .collect();
                discovered.push(Skill {
                    name: pled_harness_scan::neutralize(&name),
                    description: pled_harness_scan::scan(&description).text,
                    dir,
                    path: skill_path,
                    headings,
                    embedded: None,
                });
            }
        }

        let mut skills = Vec::new();
        let mut seen = HashSet::new();
        for skill in discovered {
            if seen.insert(skill.name.clone()) {
                skills.push(skill);
            }
        }

        skills.sort_by(|a, b| a.name.cmp(&b.name));

        let rendered = warnings.iter().map(ToString::to_string).collect();
        (
            Self {
                skills,
                warnings: rendered,
                ..Self::default()
            },
            warnings,
        )
    }

    pub fn skills(&self) -> &[Skill] {
        &self.skills
    }

    /// The load warnings of this registry (and of the one it was layered over).
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// These skills, plus every `base` skill whose name none of them takes;
    /// `base`'s pins, disabled names and usage file carry over, and a name
    /// `base` disabled is dropped from these skills too.
    pub fn layered_over(self, base: &SkillRegistry) -> SkillRegistry {
        let mut skills: Vec<Skill> = self
            .skills
            .into_iter()
            .filter(|s| !base.disabled.contains(&s.name))
            .collect();
        for skill in &base.skills {
            if !skills.iter().any(|s| s.name == skill.name) {
                skills.push(skill.clone());
            }
        }
        skills.sort_by(|a, b| a.name.cmp(&b.name));
        let mut warnings = self.warnings;
        warnings.extend(base.warnings.iter().cloned());
        SkillRegistry {
            skills,
            warnings,
            pinned: base.pinned.clone(),
            disabled: base.disabled.clone(),
            usage_path: base.usage_path.clone(),
        }
    }

    /// The user's global policy: names to pin and names to disable.
    pub fn with_policy(mut self, pinned: Vec<String>, disabled: Vec<String>) -> Self {
        self.disabled = disabled.into_iter().collect();
        self.skills.retain(|s| !self.disabled.contains(&s.name));
        self.pinned = pinned;
        self
    }

    /// Count skill loads in `path` (see [`SkillRegistry::record_use`]).
    pub fn with_usage_path(mut self, path: PathBuf) -> Self {
        self.usage_path = Some(path);
        self
    }

    /// Names pinned by the user's config, then by the project.
    pub fn pinned(&self) -> &[String] {
        &self.pinned
    }

    /// This registry under a project's skill set: its `disable` names leave
    /// and its `pin` names join the pins. It never re-adds a skill, so the
    /// global disabled set stays authoritative.
    pub fn with_project(mut self, project: &ProjectSkills) -> Self {
        self.skills.retain(|s| !project.disable.contains(&s.name));
        for name in &project.pin {
            if !self.pinned.contains(name) {
                self.pinned.push(name.clone());
            }
        }
        self
    }

    pub fn push_warning(&mut self, warning: String) {
        self.warnings.push(warning);
    }

    pub fn get(&self, name: &str) -> Option<&Skill> {
        self.skills.iter().find(|s| s.name == name)
    }

    /// Frontmatter-stripped body, truncated to `max_bytes` on a char boundary with a trailing marker.
    pub fn body(&self, name: &str, max_bytes: usize) -> Result<String, SkillError> {
        let content = self.read(name)?;
        let (_name, _desc, body) = parse_frontmatter(&content, &self.dir_name(name));
        Ok(view::scanned_clip(body, max_bytes))
    }
}

/// Parse ONLY `name:` and `description:` out of the `---` frontmatter by hand.
///
/// Missing name falls back to `dir_name`; missing description becomes empty.
/// Returns `(name, description, frontmatter_stripped_body)`.
pub fn parse_frontmatter<'a>(content: &'a str, dir_name: &str) -> (String, String, &'a str) {
    let clean = content.strip_prefix('\u{feff}').unwrap_or(content);
    if let Some((fm_text, body)) = split_frontmatter_text(clean) {
        let mut name: Option<String> = None;
        let mut description: Option<String> = None;

        for line in fm_text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("name:") {
                let val = strip_quotes(rest);
                if !val.is_empty() && name.is_none() {
                    name = Some(val.to_string());
                }
            } else if let Some(rest) = trimmed.strip_prefix("description:") {
                let val = strip_quotes(rest);
                if description.is_none() {
                    description = Some(val.to_string());
                }
            }
        }

        let final_name = name.unwrap_or_else(|| dir_name.to_string());
        let final_desc = description.unwrap_or_default();
        (final_name, final_desc, body)
    } else {
        (dir_name.to_string(), String::new(), content)
    }
}

pub(crate) fn split_frontmatter_text(content: &str) -> Option<(&str, &str)> {
    if !content.starts_with("---") {
        return None;
    }
    let after_dashes = &content[3..];
    let after_first_newline = if let Some(rest) = after_dashes.strip_prefix("\r\n") {
        rest
    } else {
        after_dashes.strip_prefix('\n')?
    };

    let mut offset = 0;
    while offset < after_first_newline.len() {
        let slice = &after_first_newline[offset..];
        if let Some(rest) = slice.strip_prefix("---") {
            if let Some(body) = rest.strip_prefix("\r\n") {
                let fm = &after_first_newline[..offset];
                return Some((fm, body));
            } else if let Some(body) = rest.strip_prefix('\n') {
                let fm = &after_first_newline[..offset];
                return Some((fm, body));
            } else if rest.is_empty() {
                let fm = &after_first_newline[..offset];
                return Some((fm, ""));
            }
        }
        if let Some(pos) = slice.find('\n') {
            offset += pos + 1;
        } else {
            break;
        }
    }
    None
}

fn strip_quotes(s: &str) -> &str {
    let trimmed = s.trim();
    if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
        || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
    {
        trimmed[1..trimmed.len() - 1].trim()
    } else {
        trimmed
    }
}

#[cfg(test)]
mod skills_tests;

#[cfg(test)]
mod hybrid_tests;
#[cfg(test)]
mod scan_tests;
#[cfg(test)]
mod sections_tests;
#[cfg(test)]
mod testkit;
