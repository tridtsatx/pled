//! A session's skills: the project's own skill directories layered over the
//! daemon-wide registry.
//!
//! The project layer is built lazily and kept until a `SKILL.md` under its
//! roots appears, disappears or changes mtime — checked on every
//! [`SkillOverlay::current`] by listing the roots and stat-ing each
//! `SKILL.md` (no watcher, no timer). One cached layer per overlay; the
//! session that owns the overlay frees it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use crate::SkillRegistry;

/// What the project layer was built from: every `SKILL.md` under the roots
/// with its mtime, in scan order.
type Stamp = Vec<(PathBuf, Option<SystemTime>)>;

#[derive(Debug, Default)]
pub struct SkillOverlay {
    base: Arc<SkillRegistry>,
    /// Project roots, highest precedence first.
    dirs: Vec<PathBuf>,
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
            cached: Mutex::new(None),
        }
    }

    /// The project skill dirs of `cwd` over `base`.
    pub fn for_project(base: Arc<SkillRegistry>, cwd: &Path) -> Self {
        Self::new(base, project_skill_dirs(cwd))
    }

    /// The skills the session sees now; load warnings ride along in
    /// [`SkillRegistry::warnings`].
    pub fn current(&self) -> Arc<SkillRegistry> {
        let stamp = stamp(&self.dirs);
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
        let registry = Arc::new(project.layered_over(&self.base));
        *cached = Some((stamp, registry.clone()));
        registry
    }
}

/// Every `<root>/<child>/SKILL.md` that exists, with its mtime. Unreadable
/// roots are skipped here; the load that follows reports them.
fn stamp(dirs: &[PathBuf]) -> Stamp {
    let mut out = Vec::new();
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
