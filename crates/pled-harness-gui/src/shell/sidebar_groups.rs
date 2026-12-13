//! The sidebar's grouping: a "Pinned" group of pinned sessions from every project at the top,
//! then the project groups, pinned projects first. Pure; the render and the keyboard order
//! (`session_nav`) both read it, so rows and `Ctrl+1…9` always agree.

use pled_harness_i18n::t;

use std::path::{Path, PathBuf};

use crate::overlays::sessions::{SessionEntry, group_sessions_by_project};

/// What a sidebar group is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupKind {
    /// Pinned sessions, whatever their project.
    Pinned,
    Project {
        cwd: PathBuf,
        pinned: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarGroup {
    pub kind: GroupKind,
    /// Header text.
    pub title: String,
    /// Indices into the entries the groups were built from, top to bottom.
    pub rows: Vec<usize>,
}

/// Groups `entries` for the sidebar. A pinned session lives in the Pinned group only; a project
/// left with no other session shows no header. `pinned_projects` is in pin order.
pub fn sidebar_groups(entries: &[SessionEntry], pinned_projects: &[PathBuf]) -> Vec<SidebarGroup> {
    let mut pinned_rows: Vec<usize> = (0..entries.len())
        .filter(|&ix| entries[ix].meta.pinned)
        .collect();
    pinned_rows.sort_by(|&a, &b| {
        entries[b]
            .meta
            .updated_at_ms
            .cmp(&entries[a].meta.updated_at_ms)
            .then_with(|| a.cmp(&b))
    });

    let pin_rank = |cwd: &Path| pinned_projects.iter().position(|p| p == cwd);
    let mut projects: Vec<SidebarGroup> = group_sessions_by_project(entries)
        .into_iter()
        .filter_map(|group| {
            let rows: Vec<usize> = group
                .session_indices
                .into_iter()
                .filter(|&ix| !entries[ix].meta.pinned)
                .collect();
            (!rows.is_empty()).then(|| SidebarGroup {
                kind: GroupKind::Project {
                    pinned: pin_rank(&group.cwd).is_some(),
                    cwd: group.cwd,
                },
                title: group.project_name,
                rows,
            })
        })
        .collect();
    // Stable: pinned projects in pin order, then the rest as `group_sessions_by_project` ordered them.
    projects.sort_by_key(|group| match &group.kind {
        GroupKind::Project { cwd, .. } => pin_rank(cwd).unwrap_or(usize::MAX),
        GroupKind::Pinned => usize::MAX,
    });

    let mut groups = Vec::with_capacity(projects.len() + 1);
    if !pinned_rows.is_empty() {
        groups.push(SidebarGroup {
            kind: GroupKind::Pinned,
            title: t!("shell-sidebar-group-pinned"),
            rows: pinned_rows,
        });
    }
    groups.extend(projects);
    groups
}

#[cfg(test)]
#[path = "sidebar_groups_tests.rs"]
mod sidebar_groups_tests;
