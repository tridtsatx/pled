//! Where a project's git metadata lives and which parts of it must not be
//! writable by commands the agent runs.
//!
//! Git runs code named in `.git/config` (`core.fsmonitor`, `core.hooksPath`,
//! `core.sshCommand`, filter drivers) and in `.git/hooks`, so both are
//! read-only, as is the per-worktree `config.worktree`. A *linked* worktree
//! (`git worktree add`) has a `.git` **file** pointing at
//! `<common>/worktrees/<name>`; the repository's objects, refs and index live
//! in `<common>`, which commits need to write. That directory is allowed only
//! when the link is verified in both directions: the file points at a git
//! directory whose `gitdir` file points back at this project's `.git` file. A
//! cloned repository cannot name an arbitrary directory that way.
//!
//! The `.git` file itself is read-only too: rewriting it would redirect git.

use std::path::{Path, PathBuf};

use crate::fsresolve::resolve_path;
use crate::lists::ResolveWarning;

/// Longest `.git` / `gitdir` file read; a real one is a single line.
const MAX_LINK_FILE_BYTES: u64 = 4096;

/// The git-related paths of one project.
#[derive(Debug, Default)]
pub(crate) struct GitLayout {
    /// Not writable (config, hooks, the `.git` link file).
    pub protected: Vec<PathBuf>,
    /// The common git directory of a verified linked worktree.
    pub writable: Vec<PathBuf>,
    pub warning: Option<ResolveWarning>,
}

/// Inspect `<root>/.git`. `root` is canonical.
pub(crate) fn git_layout(root: &Path) -> GitLayout {
    let dot_git = root.join(".git");
    let is_link_file = std::fs::symlink_metadata(&dot_git).is_ok_and(|meta| meta.is_file());
    if !is_link_file {
        // A directory, or nothing yet (`git init` later): the protected paths
        // still apply once they exist.
        return GitLayout {
            protected: git_dir_protected(&dot_git, &dot_git),
            ..GitLayout::default()
        };
    }
    match verified_worktree(root, &dot_git) {
        Ok((gitdir, common)) => {
            let mut protected = git_dir_protected(&common, &gitdir);
            protected.push(dot_git);
            GitLayout {
                protected,
                writable: vec![common],
                warning: None,
            }
        }
        Err(reason) => GitLayout {
            protected: vec![dot_git.clone()],
            writable: Vec::new(),
            warning: Some(ResolveWarning::WorktreeUnverified {
                git_file: dot_git,
                reason,
            }),
        },
    }
}

/// `config`, `config.worktree` and `hooks` of a git dir pair (the common dir
/// and the worktree's private one are the same directory for a plain repo).
fn git_dir_protected(common: &Path, private: &Path) -> Vec<PathBuf> {
    let mut paths = vec![
        common.join("config"),
        common.join("config.worktree"),
        common.join("hooks"),
    ];
    if private != common {
        paths.push(private.join("config.worktree"));
    }
    paths
}

/// `(worktree git dir, common git dir)` of a linked worktree whose backlink checks out.
fn verified_worktree(root: &Path, dot_git: &Path) -> Result<(PathBuf, PathBuf), String> {
    let text = read_small(dot_git)?;
    let target = text
        .lines()
        .find_map(|line| line.strip_prefix("gitdir:"))
        .map(str::trim)
        .filter(|target| !target.is_empty())
        .ok_or("the .git file has no 'gitdir:' line")?;
    let gitdir = resolve_path(&absolute(target, root)).map_err(|err| err.to_string())?;
    if !gitdir.is_dir() {
        return Err(format!("{} is not a directory", gitdir.display()));
    }
    let common = match (gitdir.parent(), gitdir.parent().and_then(Path::parent)) {
        (Some(worktrees), Some(common))
            if worktrees.file_name().is_some_and(|n| n == "worktrees") =>
        {
            common.to_path_buf()
        }
        _ => {
            return Err(format!(
                "{} is not a linked worktree directory (<repository>/worktrees/<name>)",
                gitdir.display()
            ));
        }
    };
    let backlink = read_small(&gitdir.join("gitdir"))
        .map_err(|err| format!("{} has no usable gitdir file: {err}", gitdir.display()))?;
    let back = resolve_path(&absolute(backlink.trim(), &gitdir)).map_err(|err| err.to_string())?;
    if back != dot_git {
        return Err(format!(
            "{} points back at {}, not at this project",
            gitdir.display(),
            back.display()
        ));
    }
    if !common.join("HEAD").is_file() {
        return Err(format!("{} is not a git directory", common.display()));
    }
    Ok((gitdir, common))
}

fn absolute(raw: &str, base: &Path) -> PathBuf {
    let path = Path::new(raw);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    }
}

fn read_small(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let mut text = String::new();
    file.take(MAX_LINK_FILE_BYTES)
        .read_to_string(&mut text)
        .map_err(|err| format!("{}: {err}", path.display()))?;
    Ok(text)
}

#[cfg(test)]
#[path = "gitdir_tests.rs"]
mod gitdir_tests;
