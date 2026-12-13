//! Multi-selection of sidebar sessions: Ctrl/Cmd+click toggles one, Shift+click selects the
//! range from the anchor in the visible order, Esc clears. Pure; the shell feeds it the
//! visible order (`session_nav::sidebar_order`) and acts on [`SidebarSelection::ids`].

use std::collections::HashSet;

use pled_harness_types::SessionId;

#[derive(Clone, Debug, Default)]
pub struct SidebarSelection {
    selected: HashSet<SessionId>,
    /// The row a Shift+click range starts from: the last one clicked.
    anchor: Option<SessionId>,
}

impl SidebarSelection {
    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    pub fn contains(&self, id: &SessionId) -> bool {
        self.selected.contains(id)
    }

    pub fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }

    /// Ctrl/Cmd+click: flips `id` and makes it the anchor.
    pub fn toggle(&mut self, id: &SessionId) {
        if !self.selected.remove(id) {
            self.selected.insert(id.clone());
        }
        self.anchor = Some(id.clone());
    }

    /// Shift+click: selects the rows between the anchor and `to` inclusive (replacing what was
    /// selected). Without an anchor, `fallback` (the open session) starts the range; without
    /// either, or when the anchor is no longer listed, `to` alone is selected. The anchor stays,
    /// so a second Shift+click re-ranges from the same row.
    pub fn select_range(
        &mut self,
        order: &[SessionId],
        to: &SessionId,
        fallback: Option<&SessionId>,
    ) {
        let position = |id: &SessionId| order.iter().position(|o| o == id);
        let start = self
            .anchor
            .as_ref()
            .and_then(position)
            .or_else(|| fallback.and_then(position));
        let Some(end) = position(to) else {
            return;
        };
        let start = start.unwrap_or(end);
        let (lo, hi) = (start.min(end), start.max(end));
        self.selected = order[lo..=hi].iter().cloned().collect();
        if self.anchor.as_ref().and_then(position).is_none() {
            self.anchor = Some(order[start].clone());
        }
    }

    /// The selected sessions that are still listed, in visible order. Counts and actions go
    /// through this, so a session that was deleted meanwhile is never counted or sent.
    pub fn ids(&self, order: &[SessionId]) -> Vec<SessionId> {
        order
            .iter()
            .filter(|id| self.selected.contains(*id))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
#[path = "sidebar_select_tests.rs"]
mod sidebar_select_tests;
