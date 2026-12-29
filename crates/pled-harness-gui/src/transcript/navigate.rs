//! Moving around the transcript: jump between your own messages, top/bottom, the last
//! reply's text, and find-in-transcript. Pure decisions first, the `TranscriptView` glue after.
//!
//! Find marks whole messages, not words: a message that contains the query is tinted, the
//! current one is tinted stronger and scrolled into view. Words inside a rendered message are
//! not highlighted individually (the markdown view has no highlight ranges yet).

use gpui::{Context, Focusable as _, ListOffset, px};

use super::model::{TimelineEntry, TimelineEntryKind};
use super::view::TranscriptView;

/// Text a find can match in `entry`; `None` for rows with no prose (tools, status rows).
fn searchable(entry: &TimelineEntry) -> Option<&str> {
    match &entry.kind {
        TimelineEntryKind::User { text, .. }
        | TimelineEntryKind::Assistant { text, .. }
        | TimelineEntryKind::Notice { text, .. }
        | TimelineEntryKind::WarnBlock { text, .. }
        | TimelineEntryKind::AgentMessage { text, .. } => Some(text),
        TimelineEntryKind::HistoryBanner { .. }
        | TimelineEntryKind::Thinking { .. }
        | TimelineEntryKind::Tool { .. }
        | TimelineEntryKind::ToolGroup { .. }
        | TimelineEntryKind::Permission { .. }
        | TimelineEntryKind::PendingQuestions { .. }
        | TimelineEntryKind::AnsweredQuestion { .. }
        | TimelineEntryKind::BackgroundResult { .. }
        | TimelineEntryKind::TurnEnd { .. }
        | TimelineEntryKind::Working { .. } => None,
    }
}

/// Whether `entry` contains `needle` (already lowercased; case-insensitive match).
pub(super) fn entry_matches(entry: &TimelineEntry, needle: &str) -> bool {
    !needle.is_empty() && searchable(entry).is_some_and(|text| text.to_lowercase().contains(needle))
}

/// Indices of the entries that contain `needle` (lowercased), in timeline order.
pub fn find_hits(entries: &[TimelineEntry], needle: &str) -> Vec<usize> {
    entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry_matches(entry, needle))
        .map(|(ix, _)| ix)
        .collect()
}

/// The hit after (`delta` 1) or before (`delta` -1) `current`, wrapping around; without a
/// current hit, the first one at or after `from` (the top of the view) going forward, or the
/// last one before it going back.
pub fn step_hit(hits: &[usize], current: Option<usize>, from: usize, delta: i32) -> Option<usize> {
    if hits.is_empty() {
        return None;
    }
    let len = hits.len();
    let pos = match current.and_then(|c| hits.iter().position(|h| *h == c)) {
        Some(pos) => (pos as i64 + i64::from(delta)).rem_euclid(len as i64) as usize,
        None if delta >= 0 => hits.iter().position(|h| *h >= from).unwrap_or(0),
        None => hits.iter().rposition(|h| *h < from).unwrap_or(len - 1),
    };
    hits.get(pos).copied()
}

/// Your own messages in `entries`: `(entry index, turn number, text)`.
pub fn own_messages(entries: &[TimelineEntry]) -> Vec<(usize, usize, &str)> {
    entries
        .iter()
        .enumerate()
        .filter_map(|(ix, entry)| match &entry.kind {
            TimelineEntryKind::User {
                turn_number, text, ..
            } => Some((ix, *turn_number, text.as_str())),
            TimelineEntryKind::HistoryBanner { .. }
            | TimelineEntryKind::Assistant { .. }
            | TimelineEntryKind::Thinking { .. }
            | TimelineEntryKind::Tool { .. }
            | TimelineEntryKind::ToolGroup { .. }
            | TimelineEntryKind::Permission { .. }
            | TimelineEntryKind::PendingQuestions { .. }
            | TimelineEntryKind::AnsweredQuestion { .. }
            | TimelineEntryKind::Notice { .. }
            | TimelineEntryKind::WarnBlock { .. }
            | TimelineEntryKind::BackgroundResult { .. }
            | TimelineEntryKind::AgentMessage { .. }
            | TimelineEntryKind::TurnEnd { .. }
            | TimelineEntryKind::Working { .. } => None,
        })
        .collect()
}

/// The own message to jump to from the view's top item `top`: the nearest one strictly
/// above (backward) or strictly below (forward); `None` when there is none that way.
pub fn neighbour_message(user_ixs: &[usize], top: usize, forward: bool) -> Option<usize> {
    if forward {
        user_ixs.iter().copied().find(|ix| *ix > top)
    } else {
        user_ixs.iter().rev().copied().find(|ix| *ix < top)
    }
}

/// Text of the newest assistant reply that has any.
pub fn last_reply(entries: &[TimelineEntry]) -> Option<&str> {
    entries.iter().rev().find_map(|entry| match &entry.kind {
        TimelineEntryKind::Assistant { text, .. } => {
            (!text.trim().is_empty()).then_some(text.as_str())
        }
        TimelineEntryKind::HistoryBanner { .. }
        | TimelineEntryKind::User { .. }
        | TimelineEntryKind::Thinking { .. }
        | TimelineEntryKind::Tool { .. }
        | TimelineEntryKind::ToolGroup { .. }
        | TimelineEntryKind::Permission { .. }
        | TimelineEntryKind::PendingQuestions { .. }
        | TimelineEntryKind::AnsweredQuestion { .. }
        | TimelineEntryKind::Notice { .. }
        | TimelineEntryKind::WarnBlock { .. }
        | TimelineEntryKind::BackgroundResult { .. }
        | TimelineEntryKind::AgentMessage { .. }
        | TimelineEntryKind::TurnEnd { .. }
        | TimelineEntryKind::Working { .. } => None,
    })
}

/// What the find bar holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct FindState {
    pub(super) needle: String,
    pub(super) current: Option<usize>,
}

impl TranscriptView {
    /// Your own messages for the go-to list: `(entry index, turn number, text)`.
    pub fn own_message_list(&self) -> Vec<(usize, usize, String)> {
        own_messages(&self.entries)
            .into_iter()
            .map(|(ix, turn, text)| (ix, turn, text.to_owned()))
            .collect()
    }

    /// Text of the newest assistant reply, for the copy shortcut.
    pub fn last_reply_text(&self) -> Option<String> {
        last_reply(&self.entries).map(str::to_owned)
    }

    /// Scrolls so entry `ix` starts the view, leaving tail-following.
    pub fn jump_to_entry(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.list_state.scroll_to(ListOffset {
            item_ix: ix,
            offset_in_item: px(0.0),
        });
        cx.notify();
    }

    /// `Ctrl+Home`: the oldest loaded message. Reaching it asks for older history, as scrolling does.
    pub fn scroll_to_top(&mut self, cx: &mut Context<Self>) {
        self.jump_to_entry(0, cx);
    }

    /// `Alt+Up` / `Alt+Down`: the previous or next message of yours; past the last one, the end.
    pub fn jump_own_message(&mut self, forward: bool, cx: &mut Context<Self>) {
        let ixs: Vec<usize> = own_messages(&self.entries)
            .into_iter()
            .map(|(ix, ..)| ix)
            .collect();
        let top = self.list_state.logical_scroll_top();
        // Mid-message counts as "on" that message: Up goes to its start first.
        let anchor = if !forward && top.offset_in_item > px(0.0) {
            top.item_ix + 1
        } else {
            top.item_ix
        };
        match neighbour_message(&ixs, anchor, forward) {
            Some(ix) => self.jump_to_entry(ix, cx),
            None if forward => self.scroll_to_bottom(cx),
            None => {}
        }
    }

    /// Forgets measured row heights (after a UI zoom change every row has another height).
    pub fn remeasure(&mut self, cx: &mut Context<Self>) {
        self.list_state.remeasure();
        cx.notify();
    }

    /// Whether `ix` is a find hit (tinted) and whether it is the current one.
    pub(super) fn find_tint(&self, ix: usize) -> Option<bool> {
        let find = self.find.as_ref()?;
        let entry = self.entries.get(ix)?;
        entry_matches(entry, &find.needle).then_some(find.current == Some(ix))
    }

    /// Opens the find bar (or refocuses it).
    pub fn open_find(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.find.is_none() {
            self.find = Some(FindState::default());
        }
        self.find_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn is_find_open(&self) -> bool {
        self.find.is_some()
    }

    /// Esc: closes the bar and drops the tint; the caller returns focus to the composer.
    pub fn close_find(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.find.take().is_some() {
            self.find_input
                .update(cx, |input, cx| input.clear(window, cx));
            cx.notify();
        }
    }

    /// The query changed: jump to the first hit at or after the top of the view.
    pub(super) fn set_find_query(&mut self, query: &str, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut() else {
            return;
        };
        find.needle = query.trim().to_lowercase();
        find.current = None;
        self.find_step(1, cx);
    }

    #[cfg(test)]
    pub(crate) fn set_find_query_for_test(
        &mut self,
        query: &str,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.find_input
            .update(cx, |inp, cx| inp.set_text(query, window, cx));
        self.set_find_query(query, cx);
    }

    /// `Enter` / the arrows: the next (1) or previous (-1) hit, scrolled into view.
    pub fn find_step(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Some(find) = &self.find else { return };
        let hits = find_hits(&self.entries, &find.needle);
        let from = self.list_state.logical_scroll_top().item_ix;
        let next = step_hit(&hits, find.current, from, delta);
        if let Some(find) = &mut self.find {
            find.current = next;
        }
        if let Some(ix) = next {
            self.jump_to_entry(ix, cx);
        }
        cx.notify();
    }

    /// "3/12" for the bar: the current hit's rank among all, or the total when none is current.
    pub(super) fn find_counter(&self) -> String {
        let Some(find) = &self.find else {
            return String::new();
        };
        if find.needle.is_empty() {
            return String::new();
        }
        let hits = find_hits(&self.entries, &find.needle);
        match find.current.and_then(|c| hits.iter().position(|h| *h == c)) {
            Some(rank) => format!("{}/{}", rank + 1, hits.len()),
            None => format!("0/{}", hits.len()),
        }
    }
}

#[cfg(test)]
#[path = "navigate_tests.rs"]
mod navigate_tests;
