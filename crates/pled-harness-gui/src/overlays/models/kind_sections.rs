//! Advanced view with the Kind tab on `all`: chat models first, every other kind
//! under its own section header. Pure ordering; [`super::render_sections`] draws it.

use pled_harness_i18n::t;
use pled_harness_types::ModelKind;

use super::logic::FilteredModelRow;

#[cfg(test)]
#[path = "kind_sections_tests.rs"]
mod kind_sections_tests;

/// One line of the Advanced list: a section header or a model row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ListItem {
    Section {
        kind: ModelKind,
        count: usize,
    },
    /// Index into [`super::CatalogSnapshot::rows`].
    Row(usize),
}

/// Position of `kind` in the picker's kind order (chat first).
pub(super) fn kind_rank(kind: ModelKind) -> usize {
    ModelKind::ALL
        .iter()
        .position(|k| *k == kind)
        .unwrap_or(ModelKind::ALL.len())
}

/// Section header text.
pub(super) fn section_title(kind: ModelKind) -> String {
    match kind {
        ModelKind::Chat => t!("overlay-models-kind-section-chat"),
        ModelKind::Image => t!("overlay-models-kind-section-image"),
        ModelKind::Tts => "TTS".to_string(),
        ModelKind::Stt => "STT".to_string(),
        ModelKind::Embedding => t!("overlay-models-kind-section-embedding"),
        ModelKind::Rerank => t!("overlay-models-kind-section-rerank"),
        ModelKind::Video => t!("overlay-models-kind-section-video"),
        ModelKind::Other => t!("overlay-models-kind-section-other"),
    }
}

/// Lowercase label for a Kind tab or model capability chip.
pub(super) fn localized_kind_label(kind: Option<ModelKind>) -> String {
    match kind {
        None => t!("overlay-models-kind-all"),
        Some(ModelKind::Chat) => t!("overlay-models-kind-chat"),
        Some(ModelKind::Image) => t!("overlay-models-kind-image"),
        Some(ModelKind::Tts) => "tts".to_string(),
        Some(ModelKind::Stt) => "stt".to_string(),
        Some(ModelKind::Embedding) => t!("overlay-models-kind-embedding"),
        Some(ModelKind::Rerank) => t!("overlay-models-kind-rerank"),
        Some(ModelKind::Video) => t!("overlay-models-kind-video"),
        Some(ModelKind::Other) => t!("overlay-models-kind-other"),
    }
}

/// Orders `rows` for the list: with no Kind tab chosen, kinds are kept together
/// (chat first); the order inside a kind is the caller's. Stable.
pub(super) fn order_by_kind(rows: &mut [FilteredModelRow], kind_filter: Option<ModelKind>) {
    if kind_filter.is_none() {
        rows.sort_by_key(|row| kind_rank(row.model.kind));
    }
}

/// The list lines for `rows` (already ordered by [`order_by_kind`]). Sections show
/// only when no Kind tab is chosen and the rows span more than one kind.
pub(super) fn list_items(
    rows: &[FilteredModelRow],
    kind_filter: Option<ModelKind>,
) -> Vec<ListItem> {
    let mixed = rows
        .first()
        .is_some_and(|first| rows.iter().any(|r| r.model.kind != first.model.kind));
    if kind_filter.is_some() || !mixed {
        return (0..rows.len()).map(ListItem::Row).collect();
    }
    let mut items = Vec::with_capacity(rows.len() + ModelKind::ALL.len());
    let mut current: Option<ModelKind> = None;
    for (ix, row) in rows.iter().enumerate() {
        let kind = row.model.kind;
        if current != Some(kind) {
            current = Some(kind);
            let count = rows[ix..]
                .iter()
                .take_while(|r| r.model.kind == kind)
                .count();
            items.push(ListItem::Section { kind, count });
        }
        items.push(ListItem::Row(ix));
    }
    items
}

/// The list line showing row `row`.
pub(super) fn item_index_of_row(items: &[ListItem], row: usize) -> Option<usize> {
    items.iter().position(|item| *item == ListItem::Row(row))
}
