//! Which pane a list surface shows when it has no rows.

use super::{Freshness, ListHealth};

/// What a list surface shows in place of its rows (see [`list_pane`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListPane {
    /// There are rows to show.
    Rows,
    /// The list has items but the filter or search hides them all.
    NoMatch,
    /// The daemon answered and there is genuinely nothing in the list.
    Empty,
    /// Nothing has arrived yet; a reply or push will fill the surface.
    Loading,
    /// The last request failed and nothing is known to show.
    Failed { reason: String },
}

/// Which pane a list surface shows: `total` items known, `shown` of them
/// passing the current filter. An empty list is only "no matches" or "empty"
/// when an answer actually arrived — a list that did not arrive is loading or
/// failed, never a claim about the user's filter.
pub fn list_pane(total: usize, shown: usize, health: &ListHealth) -> ListPane {
    if shown > 0 {
        return ListPane::Rows;
    }
    if total > 0 {
        return ListPane::NoMatch;
    }
    if health.in_flight {
        return ListPane::Loading;
    }
    if let Some(reason) = &health.failure {
        return ListPane::Failed {
            reason: reason.clone(),
        };
    }
    match health.freshness {
        Freshness::Fresh => ListPane::Empty,
        Freshness::Empty | Freshness::Cached { .. } => ListPane::Loading,
    }
}

#[cfg(test)]
#[path = "pane_tests.rs"]
mod pane_tests;
