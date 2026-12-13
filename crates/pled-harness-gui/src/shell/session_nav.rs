//! Keyboard session switching: slots (`Ctrl+1…9`) and next/previous (`Ctrl+Tab`) follow the
//! order the sidebar lists the sessions in.

use std::path::PathBuf;

use pled_harness_types::SessionId;

use super::sidebar_groups::sidebar_groups;
use crate::overlays::sessions::SessionEntry;

/// Session ids in sidebar order: the pinned group, then project group by group, each group's
/// rows top to bottom.
pub fn sidebar_order(entries: &[SessionEntry], pinned_projects: &[PathBuf]) -> Vec<SessionId> {
    sidebar_groups(entries, pinned_projects)
        .into_iter()
        .flat_map(|group| group.rows)
        .filter_map(|ix| entries.get(ix))
        .map(|entry| entry.meta.id.clone())
        .collect()
}

/// The session in slot `slot` (1-based: `Ctrl+1` is the first row).
pub fn slot_session(order: &[SessionId], slot: usize) -> Option<&SessionId> {
    order.get(slot.checked_sub(1)?)
}

/// The session `delta` rows from `current`, wrapping; the first (forward) or last (back) one
/// when `current` is not listed. `None` when there is nothing to switch to.
pub fn step_session<'a>(
    order: &'a [SessionId],
    current: Option<&SessionId>,
    delta: isize,
) -> Option<&'a SessionId> {
    if order.is_empty() {
        return None;
    }
    if order.len() < 2 && current.is_some_and(|c| order.first() == Some(c)) {
        return None;
    }
    let len = order.len() as isize;
    let next = match current.and_then(|c| order.iter().position(|id| id == c)) {
        Some(at) => (at as isize + delta).rem_euclid(len),
        None if delta >= 0 => 0,
        None => len - 1,
    };
    order.get(usize::try_from(next).ok()?)
}

#[cfg(test)]
#[path = "session_nav_tests.rs"]
mod session_nav_tests;
