//! The Simple view as pure data: the model list [`super::logic`] already built, shown as
//! "Recent", "Favourites" and one group per provider. No second catalog pipeline: the
//! rows come from the same snapshot, this only groups and walks them.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use pled_harness_types::ModelRoute;

use super::logic::{FilteredModelRow, ProviderEntry};
use super::logic_sort::recent_index;

#[cfg(test)]
#[path = "simple_logic_tests.rs"]
mod simple_logic_tests;

/// Most recent models listed in the "Recent" group.
pub(super) const RECENT_LIMIT: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum SimpleGroup {
    Recent,
    Favourites,
    Provider(String),
}

/// One line of the Simple list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SimpleItem {
    Heading {
        group: SimpleGroup,
        count: usize,
        expanded: bool,
    },
    /// `row` indexes [`super::CatalogSnapshot::rows`].
    Model { group: SimpleGroup, row: usize },
}

/// What the keyboard cursor rests on. A model can sit in several groups (Recent and
/// its provider), so the group is part of the identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SimpleKey {
    /// A provider heading (the only heading the cursor visits).
    Provider(String),
    Model {
        group: SimpleGroup,
        route: ModelRoute,
    },
}

impl SimpleKey {
    pub(super) fn route(&self) -> Option<&ModelRoute> {
        match self {
            SimpleKey::Provider(_) => None,
            SimpleKey::Model { route, .. } => Some(route),
        }
    }
}

/// Lays out the list. `rows` are the chat models of the signed-in providers, already
/// filtered by the query and ordered (by match score while searching).
///
/// While `searching`, only provider groups with a match remain, every one open, the
/// best match first. Otherwise: Recent (newest first, capped), Favourites, then each
/// provider in catalog order, open only when in `expanded`.
#[cfg(test)]
pub(super) fn build_simple_items(
    rows: &[FilteredModelRow],
    providers: &[ProviderEntry],
    recent: &[String],
    expanded: &HashSet<String>,
    searching: bool,
) -> Vec<SimpleItem> {
    build_simple_items_filtered(rows, providers, recent, expanded, searching, None)
}

pub(super) fn build_simple_items_filtered(
    rows: &[FilteredModelRow],
    providers: &[ProviderEntry],
    recent: &[String],
    expanded: &HashSet<String>,
    searching: bool,
    provider_filter: Option<&str>,
) -> Vec<SimpleItem> {
    if let Some(pid) = provider_filter {
        return (0..rows.len())
            .filter(|&ix| rows[ix].model.route.provider == pid)
            .map(|row| SimpleItem::Model {
                group: SimpleGroup::Provider(pid.to_owned()),
                row,
            })
            .collect();
    }
    let mut items = Vec::new();
    if !searching {
        let recent_positions: HashMap<String, usize> = recent
            .iter()
            .enumerate()
            .map(|(ix, route)| (route.clone(), ix))
            .collect();
        let mut recents: Vec<usize> = (0..rows.len()).filter(|&ix| rows[ix].is_recent).collect();
        recents.sort_by_key(|&ix| recent_index(&rows[ix], &recent_positions));
        recents.truncate(RECENT_LIMIT);
        push_group(&mut items, SimpleGroup::Recent, &recents, true);
        let favourites: Vec<usize> = (0..rows.len()).filter(|&ix| rows[ix].is_favorite).collect();
        push_group(&mut items, SimpleGroup::Favourites, &favourites, true);
    }

    let mut groups: Vec<(&ProviderEntry, Vec<usize>)> = providers
        .iter()
        .filter(|p| p.is_listed())
        .map(|p| {
            let members = (0..rows.len())
                .filter(|&ix| rows[ix].model.route.provider == p.id)
                .collect();
            (p, members)
        })
        .filter(|(_, members): &(_, Vec<usize>)| !members.is_empty())
        .collect();
    if searching {
        // Stable: equal scores keep catalog order.
        groups.sort_by_key(|(_, members)| {
            Reverse(members.iter().map(|&ix| rows[ix].fuzzy_score).max())
        });
    }
    for (provider, members) in groups {
        let open = searching || expanded.contains(&provider.id);
        push_group(
            &mut items,
            SimpleGroup::Provider(provider.id.clone()),
            &members,
            open,
        );
    }
    items
}

fn push_group(items: &mut Vec<SimpleItem>, group: SimpleGroup, members: &[usize], open: bool) {
    if members.is_empty() {
        return;
    }
    items.push(SimpleItem::Heading {
        group: group.clone(),
        count: members.len(),
        expanded: open,
    });
    if open {
        items.extend(members.iter().map(|&row| SimpleItem::Model {
            group: group.clone(),
            row,
        }));
    }
}

/// The cursor identity of a line; `None` for the Recent / Favourites headings.
pub(super) fn item_key(item: &SimpleItem, rows: &[FilteredModelRow]) -> Option<SimpleKey> {
    match item {
        SimpleItem::Heading {
            group: SimpleGroup::Provider(id),
            ..
        } => Some(SimpleKey::Provider(id.clone())),
        SimpleItem::Heading { .. } => None,
        SimpleItem::Model { group, row } => Some(SimpleKey::Model {
            group: group.clone(),
            route: rows.get(*row)?.model.route.clone(),
        }),
    }
}

/// The line `key` rests on.
pub(super) fn position_of(
    items: &[SimpleItem],
    rows: &[FilteredModelRow],
    key: &SimpleKey,
) -> Option<usize> {
    items
        .iter()
        .position(|item| item_key(item, rows).as_ref() == Some(key))
}

/// The cursor `delta` stops away from `current` (up or down, wrapping), over the lines
/// the cursor can rest on.
pub(super) fn step_cursor(
    items: &[SimpleItem],
    rows: &[FilteredModelRow],
    current: Option<&SimpleKey>,
    delta: isize,
) -> Option<SimpleKey> {
    let stops: Vec<SimpleKey> = items.iter().filter_map(|i| item_key(i, rows)).collect();
    if stops.is_empty() {
        return None;
    }
    let at = current
        .and_then(|key| stops.iter().position(|stop| stop == key))
        .unwrap_or(0) as isize;
    let next = (at + delta).rem_euclid(stops.len() as isize) as usize;
    stops.get(next).cloned()
}

/// Where the cursor goes after the list changed: stays when still listed, else on
/// `preferred` (the session's model), else the best match while searching, else the
/// first stop.
pub(super) fn resolve_cursor(
    items: &[SimpleItem],
    rows: &[FilteredModelRow],
    current: Option<&SimpleKey>,
    preferred: Option<&ModelRoute>,
    searching: bool,
) -> Option<SimpleKey> {
    if let Some(key) = current
        && position_of(items, rows, key).is_some()
    {
        return Some(key.clone());
    }
    let keys = || items.iter().filter_map(|i| item_key(i, rows));
    if !searching
        && let Some(route) = preferred
        && let Some(key) = keys().find(|k| k.route() == Some(route))
    {
        return Some(key);
    }
    keys()
        .find(|k| k.route().is_some())
        .or_else(|| keys().next())
}

/// The provider whose group must open for `route` to appear in the list, when it is
/// in no open group (a model that is neither recent nor a favourite).
pub(super) fn provider_to_reveal(
    items: &[SimpleItem],
    rows: &[FilteredModelRow],
    route: &ModelRoute,
) -> Option<String> {
    let shown = items
        .iter()
        .filter_map(|i| item_key(i, rows))
        .any(|k| k.route() == Some(route));
    let listed = rows.iter().any(|r| &r.model.route == route);
    (!shown && listed).then(|| route.provider.clone())
}
