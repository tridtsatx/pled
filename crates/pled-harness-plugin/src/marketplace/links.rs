//! Symlink entries of a plugin archive.
//!
//! A link is never followed as written: it could point anywhere once the plugin directory is
//! read. On Unix such an entry is dropped. Windows cannot create a symlink without a privilege
//! (and a junction covers directories only), so there the entry becomes a copy of its target
//! once everything else is unpacked (the target may come later in the archive). The copy is
//! limited to targets inside the plugin and counts against the same file and byte caps as every
//! other entry, so a hostile archive cannot multiply its size through links.

use std::path::{Component, Path, PathBuf};

use super::install::{InstallError, MAX_FILES, MAX_UNPACKED_BYTES};

/// A link entry: where it sits and what it names, both as the archive wrote them.
pub(super) struct PendingLink {
    pub at: PathBuf,
    pub target: PathBuf,
}

/// The target's location relative to the plugin root, with `.` and `..` folded away.
/// `None` when it is absolute or climbs out of the plugin.
fn resolve(at: &Path, target: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    let base = at.parent().unwrap_or(Path::new(""));
    for component in base.components().chain(target.components()) {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

/// Replace each link by a copy of its target under `dest`. A link that points outside the
/// plugin, at nothing, or at its own ancestor is skipped with a warning; the byte and file
/// caps are enforced and fail the install like for any other entry.
pub(super) fn materialize(
    dest: &Path,
    links: &[PendingLink],
    plugin_name: &str,
    written: &mut Vec<String>,
    total_bytes: &mut u64,
) -> Result<(), InstallError> {
    for link in links {
        let Some(inside) = resolve(&link.at, &link.target) else {
            log::warn!(
                "plugin {plugin_name}: the symlink {:?} points outside the plugin and is skipped",
                link.at
            );
            continue;
        };
        let from = dest.join(&inside);
        // Copying a directory into itself would never end.
        if inside.as_os_str().is_empty() || link.at.starts_with(&inside) || !from.exists() {
            log::warn!(
                "plugin {plugin_name}: the symlink {:?} names {:?}, which cannot be copied, and is skipped",
                link.at,
                link.target
            );
            continue;
        }
        log::info!(
            "plugin {plugin_name}: this OS cannot create symlinks without a privilege, so {:?} is a copy of {inside:?}",
            link.at
        );
        if let Some(parent) = dest.join(&link.at).parent() {
            std::fs::create_dir_all(parent)?;
        }
        copy_counted(&from, &dest.join(&link.at), &link.at, written, total_bytes)?;
    }
    Ok(())
}

fn copy_counted(
    from: &Path,
    to: &Path,
    rel: &Path,
    written: &mut Vec<String>,
    total_bytes: &mut u64,
) -> Result<(), InstallError> {
    let meta = std::fs::symlink_metadata(from)?;
    if meta.is_dir() {
        std::fs::create_dir_all(to)?;
        for item in std::fs::read_dir(from)? {
            let item = item?;
            let name = item.file_name();
            copy_counted(
                &item.path(),
                &to.join(&name),
                &rel.join(&name),
                written,
                total_bytes,
            )?;
        }
    } else if meta.is_file() {
        if written.len() >= MAX_FILES {
            return Err(InstallError::TooManyFiles);
        }
        *total_bytes = total_bytes.saturating_add(meta.len());
        if *total_bytes > MAX_UNPACKED_BYTES {
            return Err(InstallError::TooLarge);
        }
        std::fs::copy(from, to)?;
        written.push(rel.to_string_lossy().to_string());
    }
    Ok(())
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod links_tests;
