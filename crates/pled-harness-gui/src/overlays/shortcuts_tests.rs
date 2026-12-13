use super::*;

fn sample_entries() -> Vec<ShortcutEntry> {
    vec![
        ShortcutEntry::new("General", "Command palette", ["Ctrl", "K"])
            .alt_chord(["Shift", "Shift"]),
        ShortcutEntry::new("General", "Switch session", ["Ctrl", "P"]),
        ShortcutEntry::new("Layout", "Toggle sidebar", ["Ctrl", "B"]),
        ShortcutEntry::new("Layout", "Review changes", ["Ctrl", "Alt", "R"]),
        ShortcutEntry::new("Turn", "Stop the turn", ["Esc", "Esc"]),
    ]
}

#[test]
fn preserves_section_order_when_query_is_empty() {
    let entries = sample_entries();
    let sections = filter_shortcuts(&entries, "");
    assert_eq!(sections.len(), 3);
    assert_eq!(sections[0].section.as_ref(), "General");
    assert_eq!(sections[0].items.len(), 2);
    assert_eq!(sections[1].section.as_ref(), "Layout");
    assert_eq!(sections[1].items.len(), 2);
    assert_eq!(sections[2].section.as_ref(), "Turn");
    assert_eq!(sections[2].items.len(), 1);
}

#[test]
fn filters_by_label_and_populates_highlight_ranges() {
    let entries = sample_entries();
    let sections = filter_shortcuts(&entries, "sidebar");
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0].section.as_ref(), "Layout");
    assert_eq!(sections[0].items.len(), 1);
    assert!(!sections[0].items[0].label_highlights.is_empty());
    assert!(!sections[0].items[0].chord_matched);
}

#[test]
fn filters_by_key_chord_and_section_name() {
    let entries = sample_entries();
    let by_chord = filter_shortcuts(&entries, "Ctrl+P");
    assert_eq!(by_chord.len(), 1);
    assert_eq!(by_chord[0].items[0].entry_index, 1);
    assert!(by_chord[0].items[0].chord_matched);

    let by_alt_chord = filter_shortcuts(&entries, "Shift Shift");
    assert_eq!(by_alt_chord.len(), 1);
    assert_eq!(by_alt_chord[0].items[0].entry_index, 0);

    let by_section = filter_shortcuts(&entries, "Turn");
    assert_eq!(by_section.len(), 1);
    assert_eq!(by_section[0].section.as_ref(), "Turn");
}

#[test]
fn drops_sections_with_no_matches() {
    let entries = sample_entries();
    let none = filter_shortcuts(&entries, "nonexistent");
    assert!(none.is_empty());
}
