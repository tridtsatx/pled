use std::collections::HashSet;

use pled_harness_types::{ModelKind, ModelRoute};

use super::super::fixtures::{catalog, favourite, model};
use super::super::logic::{CatalogSnapshot, build_catalog_snapshot};
use super::super::types::{ModelPickerInput, ModelScope, ModelSort};
use super::{
    SimpleGroup, SimpleItem, SimpleKey, build_simple_items, position_of, provider_to_reveal,
    resolve_cursor, step_cursor,
};

fn snapshot(input: &ModelPickerInput, query: &str) -> CatalogSnapshot {
    build_catalog_snapshot(
        input,
        query,
        &ModelScope::All,
        &HashSet::new(),
        Some(ModelKind::Chat),
        ModelSort::Provider,
    )
}

fn layout(
    input: &ModelPickerInput,
    snap: &CatalogSnapshot,
    expanded: &[&str],
    searching: bool,
) -> Vec<SimpleItem> {
    let expanded = expanded.iter().map(|s| s.to_string()).collect();
    build_simple_items(
        &snap.rows,
        &snap.providers,
        &input.recent_models,
        &expanded,
        searching,
    )
}

/// `Heading` lines as `Recent` / `Favourites` / the provider id, models as their id.
fn shape(items: &[SimpleItem], snap: &CatalogSnapshot) -> Vec<String> {
    items
        .iter()
        .map(|item| match item {
            SimpleItem::Heading {
                group, expanded, ..
            } => {
                let name = match group {
                    SimpleGroup::Recent => "Recent",
                    SimpleGroup::Favourites => "Favourites",
                    SimpleGroup::Provider(id) => id.as_str(),
                };
                format!("# {name}{}", if *expanded { "" } else { " (closed)" })
            }
            SimpleItem::Model { row, .. } => snap.rows[*row].model.route.model.clone(),
        })
        .collect()
}

#[test]
fn recent_then_favourites_then_collapsed_providers() {
    let mut input = catalog();
    input.recent_models = vec!["anthropic/sonnet".into(), "openai/mini".into()];
    favourite(&mut input, "anthropic/haiku");
    let snap = snapshot(&input, "");
    let items = layout(&input, &snap, &[], false);
    assert_eq!(
        shape(&items, &snap),
        [
            "# Recent",
            "sonnet",
            "mini",
            "# Favourites",
            "haiku",
            "# anthropic (closed)",
            "# openai (closed)",
        ]
    );
}

#[test]
fn recent_is_newest_first_and_capped() {
    let mut input = catalog();
    for id in ["a1", "a2", "a3"] {
        input
            .models
            .push(model("anthropic", id, id, ModelKind::Chat));
    }
    input.recent_models = ["a3", "mini", "a1", "opus", "a2", "haiku", "sonnet"]
        .iter()
        .map(|m| {
            let provider = if *m == "mini" { "openai" } else { "anthropic" };
            format!("{provider}/{m}")
        })
        .collect();
    let snap = snapshot(&input, "");
    let items = layout(&input, &snap, &[], false);
    let recent: Vec<_> = shape(&items, &snap)
        .into_iter()
        .skip(1)
        .take_while(|l| !l.starts_with('#'))
        .collect();
    assert_eq!(recent, ["a3", "mini", "a1", "opus", "a2"]);
}

#[test]
fn empty_groups_are_not_listed_and_chat_only() {
    let input = catalog();
    let snap = snapshot(&input, "");
    let items = layout(&input, &snap, &[], false);
    assert_eq!(
        shape(&items, &snap),
        ["# anthropic (closed)", "# openai (closed)"]
    );
    // The image and TTS models never reach the list.
    assert!(snap.rows.iter().all(|r| r.model.kind == ModelKind::Chat));
}

#[test]
fn expanded_provider_lists_its_models() {
    let input = catalog();
    let snap = snapshot(&input, "");
    let items = layout(&input, &snap, &["openai"], false);
    assert_eq!(
        shape(&items, &snap),
        ["# anthropic (closed)", "# openai", "gpt", "mini"]
    );
    let SimpleItem::Heading { count, .. } = &items[0] else {
        panic!("heading first");
    };
    assert_eq!(*count, 3);
}

#[test]
fn search_opens_matching_groups_and_drops_the_rest() {
    let mut input = catalog();
    input.recent_models = vec!["anthropic/sonnet".into()];
    let snap = snapshot(&input, "mini");
    let items = layout(&input, &snap, &[], true);
    // No Recent / Favourites, the anthropic group has no match and is gone.
    assert_eq!(shape(&items, &snap), ["# openai", "mini"]);
}

#[test]
fn search_orders_provider_groups_by_best_match() {
    let input = catalog();
    let snap = snapshot(&input, "gpt");
    let items = layout(&input, &snap, &[], true);
    let heads: Vec<_> = shape(&items, &snap)
        .into_iter()
        .filter(|l| l.starts_with('#'))
        .collect();
    assert_eq!(heads, ["# openai"]);
    let snap = snapshot(&input, "o");
    let items = layout(&input, &snap, &[], true);
    // Every group is open while searching, whatever `expanded` says.
    assert!(items.iter().all(|i| match i {
        SimpleItem::Heading { expanded, .. } => *expanded,
        SimpleItem::Model { .. } => true,
    }));
}

#[test]
fn cursor_visits_models_and_provider_headings_only() {
    let mut input = catalog();
    input.recent_models = vec!["anthropic/sonnet".into()];
    let snap = snapshot(&input, "");
    let items = layout(&input, &snap, &[], false);
    let first = step_cursor(&items, &snap.rows, None, 0).expect("a stop");
    assert!(matches!(
        &first,
        SimpleKey::Model {
            group: SimpleGroup::Recent,
            ..
        }
    ));
    let second = step_cursor(&items, &snap.rows, Some(&first), 1).expect("next");
    assert_eq!(second, SimpleKey::Provider("anthropic".into()));
    let third = step_cursor(&items, &snap.rows, Some(&second), 1).expect("next");
    assert_eq!(third, SimpleKey::Provider("openai".into()));
    // Wraps both ways.
    let wrapped = step_cursor(&items, &snap.rows, Some(&third), 1).expect("wrap");
    assert_eq!(wrapped, first);
    let back = step_cursor(&items, &snap.rows, Some(&first), -1).expect("wrap back");
    assert_eq!(back, third);
}

#[test]
fn cursor_prefers_the_session_model_then_first_model() {
    let mut input = catalog();
    input.recent_models = vec!["anthropic/sonnet".into(), "openai/mini".into()];
    let snap = snapshot(&input, "");
    let items = layout(&input, &snap, &[], false);
    let mini = ModelRoute::new("openai", "mini");
    let key = resolve_cursor(&items, &snap.rows, None, Some(&mini), false).expect("cursor");
    assert_eq!(key.route(), Some(&mini));
    let key = resolve_cursor(&items, &snap.rows, None, None, false).expect("cursor");
    assert_eq!(key.route(), Some(&ModelRoute::new("anthropic", "sonnet")));
    // A cursor still in the list stays; a searching list ignores the session model.
    let kept = SimpleKey::Provider("openai".into());
    assert_eq!(
        resolve_cursor(&items, &snap.rows, Some(&kept), Some(&mini), false),
        Some(kept)
    );
    let gone = SimpleKey::Provider("nobody".into());
    let key = resolve_cursor(&items, &snap.rows, Some(&gone), Some(&mini), true).expect("cursor");
    assert_eq!(key.route(), Some(&ModelRoute::new("anthropic", "sonnet")));
}

#[test]
fn a_model_in_no_open_group_asks_for_its_provider_to_open() {
    let mut input = catalog();
    input.recent_models = vec!["anthropic/sonnet".into()];
    let snap = snapshot(&input, "");
    let closed = layout(&input, &snap, &[], false);
    let opus = ModelRoute::new("anthropic", "opus");
    let sonnet = ModelRoute::new("anthropic", "sonnet");
    assert_eq!(
        provider_to_reveal(&closed, &snap.rows, &opus),
        Some("anthropic".to_string())
    );
    // Already under Recent: nothing to open. Unknown routes are none of our business.
    assert_eq!(provider_to_reveal(&closed, &snap.rows, &sonnet), None);
    let ghost = ModelRoute::new("anthropic", "ghost");
    assert_eq!(provider_to_reveal(&closed, &snap.rows, &ghost), None);
}

#[test]
fn the_fusion_entry_is_a_cursor_stop_in_its_providers_group_like_any_model() {
    let mut input = catalog();
    input
        .models
        .push(model("openai", "fusion", "Fusion", ModelKind::Chat));
    let snap = snapshot(&input, "");
    let items = layout(&input, &snap, &["openai"], false);
    assert!(shape(&items, &snap).contains(&"fusion".to_string()));
    let key = SimpleKey::Model {
        group: SimpleGroup::Provider("openai".into()),
        route: ModelRoute::new("openai", "fusion"),
    };
    assert!(position_of(&items, &snap.rows, &key).is_some());
    assert_eq!(
        key.route().map(pled_harness_types::is_fusion_route),
        Some(true),
        "the picker keys its selectors off this route"
    );
}
