//! A session's skills: the project's own skill directories layered over the
//! daemon-wide registry.
//!
//! The project layer is built lazily and kept until a `SKILL.md` under its
//! roots, or the project's `.pled/skills.toml`, appears, disappears or
//! changes mtime — checked on every
//! [`SkillOverlay::current`] by listing the roots and stat-ing each
//! `SKILL.md` (no watcher, no timer). One cached layer per overlay; the
//! session that owns the overlay frees it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use crate::{ProjectSkills, SkillRegistry};

/// What the project layer was built from: every `SKILL.md` under the roots
/// with its mtime, in scan order.
type Stamp = Vec<(PathBuf, Option<SystemTime>)>;

#[derive(Debug, Default)]
pub struct SkillOverlay {
    base: Arc<SkillRegistry>,
    /// Project roots, highest precedence first.
    dirs: Vec<PathBuf>,
    /// The project root whose `.pled/skills.toml` applies, if any.
    project: Option<PathBuf>,
    cached: Mutex<Option<(Stamp, Arc<SkillRegistry>)>>,
}

/// `<cwd>/.pled/skills`, then `<cwd>/.claude/skills`.
pub fn project_skill_dirs(cwd: &Path) -> Vec<PathBuf> {
    vec![
        cwd.join(".pled").join("skills"),
        cwd.join(".claude").join("skills"),
    ]
}

impl SkillOverlay {
    /// `dirs` shadow `base` by skill name, the first dir winning.
    pub fn new(base: Arc<SkillRegistry>, dirs: Vec<PathBuf>) -> Self {
        Self {
            base,
            dirs,
            project: None,
            cached: Mutex::new(None),
        }
    }

    /// The project skill dirs and skill set (`.pled/skills.toml`) of `cwd`
    /// over `base`.
    pub fn for_project(base: Arc<SkillRegistry>, cwd: &Path) -> Self {
        Self {
            project: Some(cwd.to_path_buf()),
            ..Self::new(base, project_skill_dirs(cwd))
        }
    }

    /// The skills the session sees now; load warnings ride along in
    /// [`SkillRegistry::warnings`].
    pub fn current(&self) -> Arc<SkillRegistry> {
        let stamp = stamp(&self.dirs, self.project.as_deref());
        let mut cached = self.cached.lock().unwrap_or_else(|p| p.into_inner());
        if stamp.is_empty() {
            *cached = None;
            return self.base.clone();
        }
        if let Some((seen, registry)) = cached.as_ref()
            && *seen == stamp
        {
            return registry.clone();
        }
        let (project, _) = SkillRegistry::load(&self.dirs);
        let mut registry = project.layered_over(&self.base);
        if let Some(root) = &self.project {
            match ProjectSkills::read(root) {
                Ok(Some(set)) => registry = registry.with_project(&set),
                Ok(None) => {}
                Err(err) => registry.push_warning(err.to_string()),
            }
        }
        let registry = Arc::new(registry);
        *cached = Some((stamp, registry.clone()));
        registry
    }
}

/// Every `<root>/<child>/SKILL.md` that exists, with its mtime, and the
/// project's `skills.toml`. Unreadable roots are skipped here; the load that
/// follows reports them.
fn stamp(dirs: &[PathBuf], project: Option<&Path>) -> Stamp {
    let mut out = Vec::new();
    if let Some(file) = project.map(ProjectSkills::path)
        && let Ok(meta) = std::fs::metadata(&file)
        && meta.is_file()
    {
        out.push((file, meta.modified().ok()));
    }
    for root in dirs {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path().join("SKILL.md"))
            .collect();
        files.sort();
        for file in files {
            if let Ok(meta) = std::fs::metadata(&file)
                && meta.is_file()
            {
                out.push((file, meta.modified().ok()));
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "overlay_tests.rs"]
mod overlay_tests;
