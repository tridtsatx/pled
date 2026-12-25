//! Cross-tab ranked settings search covering both static `settings_catalog` rows and
//! live dynamic rows through a single scoring pipeline, plus UTF-8 byte highlight helpers.

use std::ops::Range;

use pled_harness_app::model_catalog::fuzzy_score;
use pled_harness_app::settings_catalog::{self, Row, tab_rows};
use pled_harness_config::registry::SettingsTab;

use crate::remote::gate;

pub use super::settings_dynamic::{
    DynamicRow, DynamicRowTarget, SearchableRow, SettingsFocusTarget, dynamic_rows_from_input,
};
use super::settings_logic::SettingsInput;

/// Full ranked match item with highlight spans for label and key/id.
#[derive(Clone, Debug, PartialEq)]
pub struct RankedSettingHit {
    pub item: SearchableRow,
    pub score: i32,
    pub label_highlights: Vec<Range<usize>>,
    pub key_highlights: Vec<Range<usize>>,
}

impl RankedSettingHit {
    pub fn tab(&self) -> SettingsTab {
        self.item.tab()
    }

    pub fn static_row(&self) -> Option<Row> {
        self.item.as_static()
    }

    pub fn dynamic_row(&self) -> Option<&DynamicRow> {
        self.item.as_dynamic()
    }
}

/// Ranked cross-tab search results plus per-tab hit counts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RankedSettingsSearch {
    pub hits: Vec<RankedSettingHit>,
    pub tab_counts: [usize; SettingsTab::ALL.len()],
}

/// Enumerates all GUI-visible placed static settings rows across every tab in display order.
pub fn all_layout_rows() -> Vec<Row> {
    let mut all = Vec::new();
    for tab in SettingsTab::ALL {
        all.extend(tab_rows(tab));
    }
    all
}

/// Ranks static settings rows across all tabs matching `query`.
pub fn rank_settings_search(query: &str) -> RankedSettingsSearch {
    let items: Vec<SearchableRow> = all_layout_rows()
        .into_iter()
        .map(SearchableRow::Static)
        .collect();
    rank_settings_search_in(&items, query)
}

/// Ranks both static `settings_catalog` rows and dynamic rows from `input` through a single
/// scoring pipeline.
pub fn rank_settings_search_with_input(input: &SettingsInput, query: &str) -> RankedSettingsSearch {
    let static_rows = all_layout_rows();
    let dynamic_rows = dynamic_rows_from_input(input);
    let mut items = Vec::with_capacity(static_rows.len() + dynamic_rows.len());
    items.extend(static_rows.into_iter().map(SearchableRow::Static));
    items.extend(dynamic_rows.into_iter().map(SearchableRow::Dynamic));
    // A remote window or Beginner Mode finds only what it shows.
    let remote = input.remote_host.is_some();
    let beginner = input.config.ui.beginner_mode;
    items.retain(|item| {
        gate::settings_tab_shown(item.tab(), remote)
            && super::beginner_gate::settings_tab_shown(item.tab(), beginner)
            && match item {
                SearchableRow::Static(row) => {
                    gate::setting_shown(row.entry.dotted_key, remote)
                        && super::beginner_gate::setting_shown(row.entry.dotted_key, beginner)
                }
                SearchableRow::Dynamic(dyn_row) => {
                    super::beginner_gate::dynamic_row_shown(&dyn_row.target, beginner)
                }
            }
    });
    rank_settings_search_in(&items, query)
}

pub(crate) fn rank_settings_search_in(
    items: &[SearchableRow],
    query: &str,
) -> RankedSettingsSearch {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return RankedSettingsSearch::default();
    }

    let terms: Vec<String> = trimmed.split_whitespace().map(str::to_lowercase).collect();
    let full_lower = trimmed.to_lowercase();

    let mut scored: Vec<(usize, RankedSettingHit)> = Vec::new();
    for (order_ix, item) in items.iter().enumerate() {
        if let Some(hit) = score_literal_terms(item, &full_lower, &terms) {
            scored.push((order_ix, hit));
        } else if terms.len() == 1
            && let Some(hit) = score_fuzzy_fallback(item, &terms[0])
        {
            scored.push((order_ix, hit));
        }
    }

    scored.sort_by(|(ix_a, a), (ix_b, b)| b.score.cmp(&a.score).then_with(|| ix_a.cmp(ix_b)));

    let mut tab_counts = [0usize; SettingsTab::ALL.len()];
    let hits = scored
        .into_iter()
        .map(|(_, hit)| {
            tab_counts[hit.item.tab().index()] += 1;
            hit
        })
        .collect();

    RankedSettingsSearch { hits, tab_counts }
}

fn score_literal_terms(
    item: &SearchableRow,
    full_lower: &str,
    terms: &[String],
) -> Option<RankedSettingHit> {
    let translated = item.as_static().map(|row| {
        (
            settings_catalog::entry_label(row.entry),
            settings_catalog::group_name(row.group),
            settings_catalog::entry_description(row.entry),
        )
    });
    let label = translated
        .as_ref()
        .map_or_else(|| item.label(), |t| t.0.as_str());
    let group = translated
        .as_ref()
        .map_or_else(|| item.group(), |t| t.1.as_str());
    let description = translated
        .as_ref()
        .map_or_else(|| item.description(), |t| t.2.as_str());
    let key = item.key();
    let label_lower = label.to_lowercase();
    let key_lower = key.to_lowercase();
    let group_lower = group.to_lowercase();
    let desc_lower = description.to_lowercase();
    let english = translated
        .as_ref()
        .filter(|t| t.0 != item.label() || t.1 != item.group() || t.2 != item.description())
        .map(|_| {
            [
                item.label().to_lowercase(),
                item.group().to_lowercase(),
                item.description().to_lowercase(),
            ]
        });

    let mut total_score = 0i32;
    let mut label_ranges = Vec::new();
    let mut key_ranges = Vec::new();

    if key_lower == *full_lower {
        total_score += 520;
    } else if label_lower == *full_lower {
        total_score += 500;
    } else if key_lower.starts_with(full_lower) {
        total_score += 240;
    } else if label_lower.starts_with(full_lower) {
        total_score += 220;
    }

    for term in terms {
        let mut matched_any = false;
        let mut best_term_score = 0i32;

        let l_hits = find_term_byte_ranges(label, term);
        if let Some(first) = l_hits.first() {
            matched_any = true;
            let pos_bonus = 30 - (first.start.min(30) as i32);
            let word_bonus = if first.start == 0 || label.as_bytes()[first.start - 1] == b' ' {
                25
            } else {
                0
            };
            best_term_score = best_term_score.max(120 + pos_bonus + word_bonus);
            label_ranges.extend(l_hits);
        }

        let k_hits = find_term_byte_ranges(key, term);
        if let Some(first) = k_hits.first() {
            matched_any = true;
            let pos_bonus = 25 - (first.start.min(25) as i32);
            best_term_score = best_term_score.max(105 + pos_bonus);
            key_ranges.extend(k_hits);
        }

        if let Some(pos) = group_lower.find(term.as_str()) {
            matched_any = true;
            best_term_score = best_term_score.max(70 - (pos.min(20) as i32));
        }

        if let Some(pos) = desc_lower.find(term.as_str()) {
            matched_any = true;
            best_term_score = best_term_score.max(35 - (pos.min(20) as i32));
        }

        if !matched_any
            && english
                .as_ref()
                .is_some_and(|fields| fields.iter().any(|field| field.contains(term.as_str())))
        {
            matched_any = true;
            best_term_score = 35;
        }
        if !matched_any {
            return None;
        }
        total_score += best_term_score;
    }

    Some(RankedSettingHit {
        item: item.clone(),
        score: total_score,
        label_highlights: coalesce_ranges(label_ranges),
        key_highlights: coalesce_ranges(key_ranges),
    })
}

fn score_fuzzy_fallback(item: &SearchableRow, term: &str) -> Option<RankedSettingHit> {
    let char_count = term.chars().count();
    if char_count < 2 {
        return None;
    }
    let min_score = (char_count as i32) * 2;
    let translated = item
        .as_static()
        .map(|row| settings_catalog::entry_label(row.entry));
    let label = translated.as_deref().unwrap_or_else(|| item.label());
    let label_match = fuzzy_match_bytes(term, label)
        .filter(|(s, _)| *s >= min_score)
        .or_else(|| {
            translated.as_ref()?;
            fuzzy_match_bytes(term, item.label())
                .filter(|(s, _)| *s >= min_score)
                .map(|(score, _)| (score, Vec::new()))
        });
    let key_match = fuzzy_match_bytes(term, item.key()).filter(|(s, _)| *s >= min_score);

    match (label_match, key_match) {
        (None, None) => None,
        (l, k) => {
            let l_score = l.as_ref().map_or(0, |(s, _)| *s);
            let k_score = k.as_ref().map_or(0, |(s, _)| *s);
            Some(RankedSettingHit {
                item: item.clone(),
                score: l_score.max(k_score),
                label_highlights: l.map(|(_, r)| r).unwrap_or_default(),
                key_highlights: k.map(|(_, r)| r).unwrap_or_default(),
            })
        }
    }
}

/// Finds all case-insensitive UTF-8 byte spans matching `term_lower` in `text`.
pub fn find_term_byte_ranges(text: &str, term_lower: &str) -> Vec<Range<usize>> {
    if term_lower.is_empty() || text.is_empty() {
        return Vec::new();
    }
    let needle: Vec<char> = term_lower.chars().flat_map(char::to_lowercase).collect();
    if needle.is_empty() {
        return Vec::new();
    }
    let lowered: Vec<(usize, usize, char)> = text
        .char_indices()
        .flat_map(|(start, ch)| {
            let end = start + ch.len_utf8();
            ch.to_lowercase().map(move |lc| (start, end, lc))
        })
        .collect();
    if lowered.len() < needle.len() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut i = 0;
    while i + needle.len() <= lowered.len() {
        if lowered[i..i + needle.len()]
            .iter()
            .zip(needle.iter())
            .all(|((_, _, a), b)| a == b)
        {
            let start = lowered[i].0;
            let end = lowered[i + needle.len() - 1].1;
            ranges.push(start..end);
            i += needle.len();
        } else {
            i += 1;
        }
    }
    coalesce_ranges(ranges)
}

/// Sorts and merges overlapping or adjacent byte ranges for `StyledText::with_highlights`.
pub fn coalesce_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.retain(|r| !r.is_empty());
    if ranges.is_empty() {
        return ranges;
    }
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(prev) if range.start <= prev.end => {
                prev.end = prev.end.max(range.end);
            }
            _ => merged.push(range),
        }
    }
    merged
}

fn fuzzy_match_bytes(query: &str, text: &str) -> Option<(i32, Vec<Range<usize>>)> {
    let score = fuzzy_score(query, text)?;
    let query_chars: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if query_chars.is_empty() {
        return Some((score, Vec::new()));
    }
    let lowered: Vec<(usize, usize, char)> = text
        .char_indices()
        .flat_map(|(start, ch)| {
            let end = start + ch.len_utf8();
            ch.to_lowercase().map(move |lc| (start, end, lc))
        })
        .collect();
    let mut ranges = Vec::new();
    let mut from = 0usize;
    for qc in query_chars {
        let pos = from + lowered.get(from..)?.iter().position(|(_, _, c)| *c == qc)?;
        ranges.push(lowered[pos].0..lowered[pos].1);
        from = pos + 1;
    }
    Some((score, coalesce_ranges(ranges)))
}
