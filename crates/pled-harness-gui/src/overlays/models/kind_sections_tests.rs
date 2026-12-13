use std::collections::HashSet;

use pled_harness_types::ModelKind;

use super::super::fixtures::catalog;
use super::super::logic::build_catalog_snapshot;
use super::super::types::{ModelScope, ModelSort};
use super::{ListItem, item_index_of_row, list_items, order_by_kind, section_title};

fn rows_for(kind: Option<ModelKind>) -> Vec<super::FilteredModelRow> {
    let mut rows = build_catalog_snapshot(
        &catalog(),
        "",
        &ModelScope::All,
        &HashSet::new(),
        kind,
        ModelSort::Provider,
    )
    .rows;
    order_by_kind(&mut rows, kind);
    rows
}

#[test]
fn all_tab_puts_chat_first_then_other_kinds_under_sections() {
    let rows = rows_for(None);
    let items = list_items(&rows, None);
    let sections: Vec<_> = items
        .iter()
        .filter_map(|item| match item {
            ListItem::Section { kind, count } => Some((*kind, *count)),
            ListItem::Row(_) => None,
        })
        .collect();
    assert_eq!(
        sections,
        [
            (ModelKind::Chat, 5),
            (ModelKind::Image, 1),
            (ModelKind::Tts, 1)
        ]
    );
    // Each section header is followed by rows of its own kind only.
    let mut kind = None;
    for item in &items {
        match item {
            ListItem::Section { kind: k, .. } => kind = Some(*k),
            ListItem::Row(ix) => assert_eq!(Some(rows[*ix].model.kind), kind),
        }
    }
    assert_eq!(items.len(), rows.len() + 3);
}

#[test]
fn grouping_keeps_the_order_inside_a_kind() {
    let rows = rows_for(None);
    let chat: Vec<_> = rows
        .iter()
        .filter(|r| r.model.kind == ModelKind::Chat)
        .map(|r| r.model.route.model.as_str())
        .collect();
    // Provider order, then name (the existing tie-break), untouched by the kind grouping.
    assert_eq!(chat, ["haiku", "opus", "sonnet", "gpt", "mini"]);
}

#[test]
fn a_chosen_kind_tab_has_no_sections() {
    let rows = rows_for(Some(ModelKind::Chat));
    let items = list_items(&rows, Some(ModelKind::Chat));
    assert!(items.iter().all(|i| matches!(i, ListItem::Row(_))));
    assert_eq!(items.len(), 5);
}

#[test]
fn a_single_kind_under_all_has_no_sections() {
    let mut rows = rows_for(None);
    rows.retain(|r| r.model.kind == ModelKind::Chat);
    let items = list_items(&rows, None);
    assert_eq!(items.len(), rows.len());
}

#[test]
fn item_index_skips_section_lines() {
    let rows = rows_for(None);
    let items = list_items(&rows, None);
    assert_eq!(
        items[0],
        ListItem::Section {
            kind: ModelKind::Chat,
            count: 5
        }
    );
    assert_eq!(item_index_of_row(&items, 0), Some(1));
    assert_eq!(item_index_of_row(&items, 99), None);
}

#[test]
fn section_titles_read_as_labels() {
    assert_eq!(section_title(ModelKind::Tts), "TTS");
    assert_eq!(section_title(ModelKind::Chat), "Chat");
}
