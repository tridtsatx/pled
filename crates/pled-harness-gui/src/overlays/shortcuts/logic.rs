//! Pure entry data model and fuzzy filtering for [`super::ShortcutsSheet`].

use std::collections::HashMap;
use std::ops::Range;

use gpui::SharedString;

use super::super::common::fuzzy_match_ranges;

/// Caller-supplied shortcut entry rendered inside [`super::ShortcutsSheet`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShortcutEntry {
    pub section: SharedString,
    pub label: SharedString,
    pub chords: Vec<Vec<SharedString>>,
    pub note: Option<SharedString>,
}

impl ShortcutEntry {
    /// Creates a shortcut entry with a single primary chord.
    pub fn new<S: Into<SharedString>>(
        section: impl Into<SharedString>,
        label: impl Into<SharedString>,
        chord: impl IntoIterator<Item = S>,
    ) -> Self {
        let primary: Vec<SharedString> = chord.into_iter().map(Into::into).collect();
        let chords = if primary.is_empty() {
            Vec::new()
        } else {
            vec![primary]
        };
        Self {
            section: section.into(),
            label: label.into(),
            chords,
            note: None,
        }
    }

    /// Appends an alternative chord (rendered as `"or <chord>"`).
    pub fn alt_chord<S: Into<SharedString>>(mut self, chord: impl IntoIterator<Item = S>) -> Self {
        let alt: Vec<SharedString> = chord.into_iter().map(Into::into).collect();
        if !alt.is_empty() {
            self.chords.push(alt);
        }
        self
    }

    /// Attaches an optional trailing hint note (for example `"or Shift Shift"`).
    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }
}

/// Matched shortcut referencing an index in [`super::ShortcutsSheet`]'s entries slice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilteredShortcutEntry {
    pub entry_index: usize,
    pub label_highlights: Vec<Range<usize>>,
    pub chord_matched: bool,
}

/// Section bucket produced by [`filter_shortcuts`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilteredShortcutSection {
    pub section: SharedString,
    pub items: Vec<FilteredShortcutEntry>,
}

/// Filters `entries` by `query` (matching label, section, chord tokens, or note) while
/// preserving caller section and entry ordering.
pub fn filter_shortcuts(entries: &[ShortcutEntry], query: &str) -> Vec<FilteredShortcutSection> {
    let trimmed = query.trim();
    let mut section_order: HashMap<SharedString, usize> = HashMap::new();
    let mut sections: Vec<FilteredShortcutSection> = Vec::new();

    for (index, entry) in entries.iter().enumerate() {
        let Some((label_highlights, chord_matched)) = match_shortcut_entry(entry, trimmed) else {
            continue;
        };
        let item = FilteredShortcutEntry {
            entry_index: index,
            label_highlights,
            chord_matched,
        };
        if let Some(&slot) = section_order.get(&entry.section) {
            sections[slot].items.push(item);
        } else {
            let slot = sections.len();
            section_order.insert(entry.section.clone(), slot);
            sections.push(FilteredShortcutSection {
                section: entry.section.clone(),
                items: vec![item],
            });
        }
    }

    sections
}

fn match_shortcut_entry(entry: &ShortcutEntry, query: &str) -> Option<(Vec<Range<usize>>, bool)> {
    if query.is_empty() {
        return Some((Vec::new(), false));
    }
    if let Some((_, ranges)) = fuzzy_match_ranges(query, entry.label.as_ref()) {
        return Some((ranges, false));
    }
    if fuzzy_match_ranges(query, entry.section.as_ref()).is_some() {
        return Some((Vec::new(), false));
    }
    for chord in &entry.chords {
        let plus_joined = chord
            .iter()
            .map(SharedString::as_ref)
            .collect::<Vec<_>>()
            .join("+");
        let space_joined = chord
            .iter()
            .map(SharedString::as_ref)
            .collect::<Vec<_>>()
            .join(" ");
        if fuzzy_match_ranges(query, &plus_joined).is_some()
            || fuzzy_match_ranges(query, &space_joined).is_some()
        {
            return Some((Vec::new(), true));
        }
    }
    if let Some(note) = &entry.note
        && fuzzy_match_ranges(query, note.as_ref()).is_some()
    {
        return Some((Vec::new(), true));
    }
    None
}
