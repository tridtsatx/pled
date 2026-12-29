//! The sidebar's grouping: active sessions grouped by project at the top, then a "Pinned"
//! group of inactive pinned sessions from every project, then the remaining project groups,
//! pinned projects first. Pure; the render and the keyboard order (`session_nav`) both read it,
//! so rows and `Ctrl+1…9` always agree.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use pled_harness_i18n::t;

use crate::overlays::sessions::{SessionEntry, SessionStatus};

/// What a sidebar group is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupKind {
    /// Pinned sessions, whatever their project.
    Pinned,
    Project {
        cwd: PathBuf,
        pinned: bool,
        active: bool,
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

struct ProjectBucket {
    cwd: PathBuf,
    title: String,
    has_waiting: bool,
    has_current: bool,
    max_updated: u64,
    first_seen: usize,
    rows: Vec<usize>,
}

fn collect_buckets(
    entries: &[SessionEntry],
    indices: impl IntoIterator<Item = usize>,
) -> Vec<ProjectBucket> {
    let mut by_cwd: HashMap<PathBuf, usize> = HashMap::new();
    let mut buckets: Vec<ProjectBucket> = Vec::new();
    for idx in indices {
        let entry = &entries[idx];
        let cwd = entry.meta.cwd.clone();
        let is_waiting = entry.status == SessionStatus::WaitingForInput;
        if let Some(&bucket_ix) = by_cwd.get(&cwd) {
            let bucket = &mut buckets[bucket_ix];
            bucket.has_waiting |= is_waiting;
            bucket.has_current |= entry.is_current;
            bucket.max_updated = bucket.max_updated.max(entry.meta.updated_at_ms);
            bucket.rows.push(idx);
        } else {
            let bucket_ix = buckets.len();
            by_cwd.insert(cwd.clone(), bucket_ix);
            buckets.push(ProjectBucket {
                cwd,
                title: entry.display_project(),
                has_waiting: is_waiting,
                has_current: entry.is_current,
                max_updated: entry.meta.updated_at_ms,
                first_seen: idx,
                rows: vec![idx],
            });
        }
    }
    buckets
}

/// Groups `entries` for the sidebar. Each session lives in exactly one group:
/// active sessions (`Running`/`WaitingForInput`) rise to the top grouped by project (even if
/// pinned), inactive pinned sessions gather in `Pinned`, and remaining sessions stay grouped by
/// project below (`pinned_projects` in pin order).
pub fn sidebar_groups(entries: &[SessionEntry], pinned_projects: &[PathBuf]) -> Vec<SidebarGroup> {
    let pin_rank = |cwd: &Path| pinned_projects.iter().position(|p| p == cwd);

    let mut active_indices = Vec::new();
    let mut pinned_rows = Vec::new();
    let mut inactive_indices = Vec::new();
    for (ix, entry) in entries.iter().enumerate() {
        if entry.status.is_active() {
            active_indices.push(ix);
        } else if entry.meta.pinned {
            pinned_rows.push(ix);
        } else {
            inactive_indices.push(ix);
        }
    }

    let mut active_buckets = collect_buckets(entries, active_indices);
    active_buckets.sort_by(|a, b| {
        b.has_waiting
            .cmp(&a.has_waiting)
            .then_with(|| b.max_updated.cmp(&a.max_updated))
            .then_with(|| a.first_seen.cmp(&b.first_seen))
    });
    for bucket in &mut active_buckets {
        bucket.rows.sort_by(|&a, &b| {
            let a_wait = entries[a].status == SessionStatus::WaitingForInput;
            let b_wait = entries[b].status == SessionStatus::WaitingForInput;
            b_wait
                .cmp(&a_wait)
                .then_with(|| {
                    entries[b]
                        .meta
                        .updated_at_ms
                        .cmp(&entries[a].meta.updated_at_ms)
                })
                .then_with(|| a.cmp(&b))
        });
    }

    pinned_rows.sort_by(|&a, &b| {
        entries[b]
            .meta
            .updated_at_ms
            .cmp(&entries[a].meta.updated_at_ms)
            .then_with(|| a.cmp(&b))
    });

    let mut inactive_buckets = collect_buckets(entries, inactive_indices);
    inactive_buckets.sort_by(|a, b| {
        b.has_current
            .cmp(&a.has_current)
            .then_with(|| b.max_updated.cmp(&a.max_updated))
            .then_with(|| a.first_seen.cmp(&b.first_seen))
    });
    // Stable: pinned projects in pin order, then the rest as ordered above.
    inactive_buckets.sort_by_key(|bucket| pin_rank(&bucket.cwd).unwrap_or(usize::MAX));
    for bucket in &mut inactive_buckets {
        bucket.rows.sort_by(|&a, &b| {
            entries[b]
                .meta
                .updated_at_ms
                .cmp(&entries[a].meta.updated_at_ms)
                .then_with(|| a.cmp(&b))
        });
    }

    let mut groups = Vec::with_capacity(active_buckets.len() + inactive_buckets.len() + 1);
    for bucket in active_buckets {
        groups.push(SidebarGroup {
            kind: GroupKind::Project {
                pinned: pin_rank(&bucket.cwd).is_some(),
                active: true,
                cwd: bucket.cwd,
            },
            title: bucket.title,
            rows: bucket.rows,
        });
    }
    if !pinned_rows.is_empty() {
        groups.push(SidebarGroup {
            kind: GroupKind::Pinned,
            title: t!("shell-sidebar-group-pinned"),
            rows: pinned_rows,
        });
    }
    for bucket in inactive_buckets {
        groups.push(SidebarGroup {
            kind: GroupKind::Project {
                pinned: pin_rank(&bucket.cwd).is_some(),
                active: false,
                cwd: bucket.cwd,
            },
            title: bucket.title,
            rows: bucket.rows,
        });
    }
    groups
}

#[cfg(test)]
#[path = "sidebar_groups_tests.rs"]
mod sidebar_groups_tests;
