//! The layout covers the registry exactly: every key placed once, nothing
//! placed that the registry does not know, every tab populated.

use std::collections::HashMap;

use super::*;

#[test]
fn every_registry_key_has_exactly_one_place() {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for group in LAYOUT {
        for key in group.keys {
            *seen.entry(key).or_default() += 1;
        }
    }
    let unplaced: Vec<&str> = SETTINGS
        .iter()
        .map(|e| e.dotted_key)
        .filter(|k| !seen.contains_key(k))
        .collect();
    assert!(
        unplaced.is_empty(),
        "registry keys with no tab/group in registry_layout.rs: {unplaced:?}"
    );
    let twice: Vec<&str> = seen
        .iter()
        .filter(|(_, n)| **n > 1)
        .map(|(k, _)| *k)
        .collect();
    assert!(twice.is_empty(), "keys placed more than once: {twice:?}");
    let unknown: Vec<&str> = seen
        .keys()
        .copied()
        .filter(|k| find_entry(k).is_none())
        .collect();
    assert!(
        unknown.is_empty(),
        "layout keys the registry does not define: {unknown:?}"
    );
}

#[test]
fn every_tab_has_a_group_and_groups_are_contiguous_in_tab_order() {
    for tab in SettingsTab::ALL {
        assert!(tab_groups(tab).next().is_some(), "{tab:?} has no group");
    }
    let order: Vec<usize> = LAYOUT.iter().map(|g| g.tab.index()).collect();
    let mut sorted = order.clone();
    sorted.sort_unstable();
    assert_eq!(
        order, sorted,
        "groups of a tab must stay together, in tab order"
    );
    for group in LAYOUT {
        assert!(!group.keys.is_empty(), "{} is empty", group.name);
        let same = LAYOUT
            .iter()
            .filter(|g| g.tab == group.tab && g.name == group.name)
            .count();
        assert_eq!(
            same, 1,
            "{:?} › {} is declared twice",
            group.tab, group.name
        );
    }
}

#[test]
fn tab_index_matches_all_order() {
    for (i, tab) in SettingsTab::ALL.iter().enumerate() {
        assert_eq!(tab.index(), i);
    }
}

#[test]
fn placement_finds_the_group() {
    let images = placement("ui.images").expect("ui.images is placed");
    assert_eq!(images.tab, SettingsTab::Appearance);
    assert_eq!(images.name, "Images");
    assert!(placement("tools.github__get_pr.enabled").is_none());
}

#[test]
fn summary_and_detail_split_on_the_first_newline() {
    let entry = SettingEntry {
        description: "How images are drawn.\nCropped, never swapped.",
        ..SETTINGS[0]
    };
    assert_eq!(entry.summary(), "How images are drawn.");
    assert_eq!(entry.detail(), Some("Cropped, never swapped."));
    let plain = SETTINGS[0];
    assert_eq!(plain.summary(), plain.description);
    assert_eq!(plain.detail(), None);
}

#[test]
fn client_scope_filters_tui_only_and_gui_only_entries() {
    let tui_entry = SettingEntry {
        clients: Clients::TuiOnly,
        ..SETTINGS[0]
    };
    assert!(tui_entry.is_for_tui());
    assert!(!tui_entry.is_for_gui());

    let gui_entry = SettingEntry {
        clients: Clients::GuiOnly,
        ..SETTINGS[0]
    };
    assert!(gui_entry.is_for_gui());
    assert!(!gui_entry.is_for_tui());

    let both_entry = SettingEntry {
        clients: Clients::Both,
        ..SETTINGS[0]
    };
    assert!(both_entry.is_for_gui());
    assert!(both_entry.is_for_tui());

    for tui_key in [
        "ui.color",
        "ui.ascii_only",
        "ui.mouse",
        "ui.vim",
        "font.family",
        "font.size",
        "font.weight",
        "keys",
        "keys.double_shift",
        "theme.overrides",
        "theme.name",
    ] {
        let entry = find_entry(tui_key).unwrap_or_else(|| panic!("missing {tui_key}"));
        assert!(entry.is_for_tui(), "{tui_key} must be visible in TUI");
        assert!(!entry.is_for_gui(), "{tui_key} must be hidden in GUI");
    }
}
