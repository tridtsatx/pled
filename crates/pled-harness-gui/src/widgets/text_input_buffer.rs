//! Pure text-editing buffer, selection, UTF-8/UTF-16 mapping, and capped undo/redo ring
//! for [`super::TextInput`].

use std::collections::VecDeque;
use std::ops::Range;

/// Default maximum snapshots retained in each undo/redo stack.
pub const UNDO_RING_CAP: usize = 128;

/// Default total byte ceiling across undo and redo snapshots (1 MiB).
pub const UNDO_MAX_BYTES: usize = 1024 * 1024;

/// Default auto-height cap for multi-line inputs (matches `.composer textarea`).
pub const DEFAULT_MULTILINE_MAX_HEIGHT: f32 = 240.0;

/// Coalescing category for consecutive edits in the undo ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditGroup {
    InsertChar,
    DeleteBack,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct EditSnapshot {
    content: String,
    selected_range: Range<usize>,
    selection_reversed: bool,
}

impl EditSnapshot {
    fn byte_size(&self) -> usize {
        self.content.len() + std::mem::size_of::<Self>()
    }
}

/// Reusable text buffer with UTF-8/UTF-16 mapping, selection, and capped undo/redo history.
#[derive(Clone, Debug)]
pub struct TextBuffer {
    pub(super) content: String,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    multiline: bool,
    max_chars: Option<usize>,
    undo_stack: VecDeque<EditSnapshot>,
    redo_stack: VecDeque<EditSnapshot>,
    undo_cap: usize,
    undo_max_bytes: usize,
    history_bytes: usize,
    last_edit_group: Option<EditGroup>,
    last_edit_cursor: usize,
}

impl TextBuffer {
    /// Creates an empty text buffer configured for single-line or multi-line editing.
    pub fn new(multiline: bool) -> Self {
        Self {
            content: String::new(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            multiline,
            max_chars: None,
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
            undo_cap: UNDO_RING_CAP,
            undo_max_bytes: UNDO_MAX_BYTES,
            history_bytes: 0,
            last_edit_group: None,
            last_edit_cursor: 0,
        }
    }

    pub fn set_max_chars(&mut self, max_chars: Option<usize>) {
        self.max_chars = max_chars;
    }

    /// Configures undo ring entry and byte limits (used for tuning and tests).
    pub fn set_undo_limits(&mut self, max_entries: usize, max_bytes: usize) {
        self.undo_cap = max_entries.max(1);
        self.undo_max_bytes = max_bytes;
        self.enforce_undo_limits();
    }

    pub fn is_multiline(&self) -> bool {
        self.multiline
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    pub fn is_empty(&self) -> bool {
        self.content.is_empty()
    }

    pub fn len(&self) -> usize {
        self.content.len()
    }

    pub fn selected_range(&self) -> Range<usize> {
        self.selected_range.clone()
    }

    pub fn selection_reversed(&self) -> bool {
        self.selection_reversed
    }

    pub fn marked_range(&self) -> Option<Range<usize>> {
        self.marked_range.clone()
    }

    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    pub fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    /// Breaks any active typing-coalesce run (e.g. after cursor moves or focus changes).
    pub fn break_undo_group(&mut self) {
        self.last_edit_group = None;
    }

    /// Sanitizes incoming text according to single-line vs multi-line rules.
    pub fn sanitize(&self, text: &str) -> String {
        if self.multiline {
            if text.contains('\r') {
                text.replace("\r\n", "\n").replace('\r', "\n")
            } else {
                text.to_owned()
            }
        } else {
            text.replace(['\r', '\n'], " ")
        }
    }

    /// Replaces the entire buffer programmatically, places the caret at the end,
    /// and resets marked text and undo history.
    pub fn set_text(&mut self, text: &str) {
        let mut next = self.sanitize(text);
        if let Some(limit) = self.max_chars {
            next = truncate_to_chars(&next, limit);
        }
        let end = next.len();
        self.content = next;
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        self.clear_history();
    }

    /// Clears all text, selection, marked range, and undo/redo history.
    pub fn clear(&mut self) {
        self.set_text("");
    }

    /// Moves the caret to `offset` (collapsing selection).
    pub fn move_to(&mut self, offset: usize) {
        let clamped = clamp_char_boundary(&self.content, offset);
        self.selected_range = clamped..clamped;
        self.selection_reversed = false;
        self.break_undo_group();
    }

    /// Extends or shrinks the active selection to `offset`.
    pub fn select_to(&mut self, offset: usize) {
        let clamped = clamp_char_boundary(&self.content, offset);
        if self.selection_reversed {
            self.selected_range.start = clamped;
        } else {
            self.selected_range.end = clamped;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.break_undo_group();
    }

    /// Selects the entire buffer.
    pub fn select_all(&mut self) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        self.break_undo_group();
    }

    /// Sets selection directly from UTF-8 byte offsets.
    pub fn set_selected_range(&mut self, range: Range<usize>) {
        let start = clamp_char_boundary(&self.content, range.start);
        let end = clamp_char_boundary(&self.content, range.end.max(start));
        self.selected_range = start..end;
        self.selection_reversed = false;
        self.break_undo_group();
    }

    /// Clears IME marked text without altering buffer contents.
    pub fn unmark_text(&mut self) {
        self.marked_range = None;
    }

    /// Replaces `range` (UTF-8 bytes) with sanitized `raw_new_text`, optionally recording undo.
    ///
    /// Returns the inserted UTF-8 byte range `(start..inserted_end)`.
    pub fn replace_range(
        &mut self,
        range: Range<usize>,
        raw_new_text: &str,
        group: Option<EditGroup>,
    ) -> Range<usize> {
        let start = clamp_char_boundary(&self.content, range.start);
        let end = clamp_char_boundary(&self.content, range.end.max(start));
        let clean = self.sanitize(raw_new_text);

        let inserted = if let Some(limit) = self.max_chars {
            let prefix_chars = self.content[..start].chars().count();
            let suffix_chars = self.content[end..].chars().count();
            let remaining = limit.saturating_sub(prefix_chars.saturating_add(suffix_chars));
            truncate_to_chars(&clean, remaining)
        } else {
            clean
        };

        let unchanged = start == end && inserted.is_empty();
        if !unchanged && let Some(edit_group) = group {
            self.record_undo_snapshot(edit_group, start, end, &inserted);
        }

        let mut next = String::with_capacity(self.content.len() - (end - start) + inserted.len());
        next.push_str(&self.content[..start]);
        next.push_str(&inserted);
        next.push_str(&self.content[end..]);
        self.content = next;

        let cursor = start + inserted.len();
        self.selected_range = cursor..cursor;
        self.selection_reversed = false;
        self.marked_range = None;
        if !unchanged && let Some(edit_group) = group {
            self.last_edit_group = Some(edit_group);
            self.last_edit_cursor = cursor;
        }
        start..cursor
    }

    /// Replaces `range` with IME preedit text, setting `marked_range` and optional relative selection.
    pub fn replace_and_mark_range(
        &mut self,
        range: Range<usize>,
        raw_new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
    ) {
        let had_marked = self.marked_range.is_some();
        let group = (!had_marked).then_some(EditGroup::Other);
        let inserted = self.replace_range(range, raw_new_text, group);
        self.marked_range = (!inserted.is_empty()).then_some(inserted.clone());
        if let Some(sel) = new_selected_range_utf16 {
            let insertion_start_utf16 = self.offset_to_utf16(inserted.start);
            let inserted_len_utf16 = self.content[inserted.clone()].encode_utf16().count();
            let sel_start = insertion_start_utf16 + sel.start.min(inserted_len_utf16);
            let sel_end = insertion_start_utf16 + sel.end.min(inserted_len_utf16);
            self.selected_range = self.range_from_utf16(&(sel_start..sel_end));
            self.selection_reversed = false;
        }
    }

    /// Reverts the last recorded edit. Returns `true` if state changed.
    pub fn undo(&mut self) -> bool {
        let Some(snapshot) = self.undo_stack.pop_back() else {
            return false;
        };
        self.history_bytes = self.history_bytes.saturating_sub(snapshot.byte_size());
        let current = self.snapshot();
        self.push_redo_snapshot(current);
        self.apply_snapshot(snapshot);
        self.break_undo_group();
        true
    }

    /// Re-applies the last undone edit. Returns `true` if state changed.
    pub fn redo(&mut self) -> bool {
        let Some(snapshot) = self.redo_stack.pop_back() else {
            return false;
        };
        self.history_bytes = self.history_bytes.saturating_sub(snapshot.byte_size());
        let current = self.snapshot();
        self.push_undo_snapshot(current);
        self.apply_snapshot(snapshot);
        self.break_undo_group();
        true
    }

    /// Converts a UTF-16 code-unit offset into a valid UTF-8 byte offset.
    pub fn offset_from_utf16(&self, offset_utf16: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for ch in self.content.chars() {
            if utf16_count >= offset_utf16 {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }
        utf8_offset
    }

    /// Converts a UTF-8 byte offset into a UTF-16 code-unit offset.
    pub fn offset_to_utf16(&self, offset_utf8: usize) -> usize {
        let clamped = clamp_char_boundary(&self.content, offset_utf8);
        self.content[..clamped].encode_utf16().count()
    }

    pub fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    pub fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    pub fn len_utf16(&self) -> usize {
        self.content.encode_utf16().count()
    }

    fn snapshot(&self) -> EditSnapshot {
        EditSnapshot {
            content: self.content.clone(),
            selected_range: self.selected_range.clone(),
            selection_reversed: self.selection_reversed,
        }
    }

    fn apply_snapshot(&mut self, snapshot: EditSnapshot) {
        self.content = snapshot.content;
        self.selected_range = snapshot.selected_range;
        self.selection_reversed = snapshot.selection_reversed;
        self.marked_range = None;
    }

    fn record_undo_snapshot(&mut self, group: EditGroup, start: usize, end: usize, inserted: &str) {
        let can_coalesce = match group {
            EditGroup::InsertChar => {
                self.last_edit_group == Some(EditGroup::InsertChar)
                    && start == end
                    && start == self.last_edit_cursor
                    && inserted.chars().count() == 1
                    && !inserted.chars().any(char::is_whitespace)
            }
            EditGroup::DeleteBack => {
                self.last_edit_group == Some(EditGroup::DeleteBack)
                    && inserted.is_empty()
                    && end == self.last_edit_cursor
                    && self.content[start..end].chars().count() == 1
                    && !self.content[start..end].contains('\n')
            }
            EditGroup::Other => false,
        };

        if !can_coalesce {
            let snap = self.snapshot();
            self.push_undo_snapshot(snap);
        }
        self.clear_redo();
    }

    fn push_undo_snapshot(&mut self, snapshot: EditSnapshot) {
        self.history_bytes += snapshot.byte_size();
        self.undo_stack.push_back(snapshot);
        self.enforce_undo_limits();
    }

    fn push_redo_snapshot(&mut self, snapshot: EditSnapshot) {
        self.history_bytes += snapshot.byte_size();
        self.redo_stack.push_back(snapshot);
        while self.redo_stack.len() > self.undo_cap {
            if let Some(evicted) = self.redo_stack.pop_front() {
                self.history_bytes = self.history_bytes.saturating_sub(evicted.byte_size());
            }
        }
    }

    fn enforce_undo_limits(&mut self) {
        while self.undo_stack.len() > self.undo_cap {
            if let Some(evicted) = self.undo_stack.pop_front() {
                self.history_bytes = self.history_bytes.saturating_sub(evicted.byte_size());
            }
        }
        while self.history_bytes > self.undo_max_bytes && self.undo_stack.len() > 1 {
            if let Some(evicted) = self.undo_stack.pop_front() {
                self.history_bytes = self.history_bytes.saturating_sub(evicted.byte_size());
            }
        }
    }

    fn clear_redo(&mut self) {
        for snap in self.redo_stack.drain(..) {
            self.history_bytes = self.history_bytes.saturating_sub(snap.byte_size());
        }
    }

    fn clear_history(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.history_bytes = 0;
        self.last_edit_group = None;
        self.last_edit_cursor = 0;
    }
}

/// Clamps `index` downward to a valid UTF-8 character boundary within `s`.
pub fn clamp_char_boundary(s: &str, mut index: usize) -> usize {
    index = index.min(s.len());
    while index > 0 && !s.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// Truncates `text` to at most `max_chars` Unicode scalar values.
pub fn truncate_to_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    text.chars().take(max_chars).collect()
}
