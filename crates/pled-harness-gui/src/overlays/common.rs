//! Shared fuzzy-match highlighting, modal layout chrome, and time/path formatting for overlays.

use std::ops::Range;
use std::path::Path;

use gpui::prelude::*;
use gpui::{
    AnyElement, HighlightStyle, Pixels, SharedString, Size, StyledText, UnderlineStyle, div, px,
};
use pled_harness_app::model_catalog::fuzzy_match;
use pled_harness_i18n::t;

use crate::theme::Theme;
use crate::widgets::text_input::clamp_char_boundary;

/// Validates, snaps to UTF-8 char boundaries, sorts, and merges highlight byte ranges so
/// `StyledText::with_highlights` never panics on out-of-bounds, mid-char, or overlapping runs.
pub(crate) fn sanitize_highlight_ranges(text: &str, ranges: &[Range<usize>]) -> Vec<Range<usize>> {
    if text.is_empty() || ranges.is_empty() {
        return Vec::new();
    }
    let mut normalized: Vec<Range<usize>> = ranges
        .iter()
        .filter_map(|r| {
            let start = clamp_char_boundary(text, r.start);
            let end = clamp_char_boundary(text, r.end);
            (start < end).then_some(start..end)
        })
        .collect();
    normalized.sort_unstable_by_key(|r| (r.start, r.end));

    let mut merged: Vec<Range<usize>> = Vec::with_capacity(normalized.len());
    for range in normalized {
        match merged.last_mut() {
            Some(prev) if range.start <= prev.end => {
                prev.end = prev.end.max(range.end);
            }
            _ => merged.push(range),
        }
    }
    merged
}

/// Matches `query` with [`pled_harness_app::model_catalog::fuzzy_match`] (whole substring first, else the
/// best-scoring alignment) and converts its char indices to coalesced UTF-8 byte ranges in `text`
/// for color+underline highlights that do not change text width.
pub(crate) fn fuzzy_match_ranges(query: &str, text: &str) -> Option<(i32, Vec<Range<usize>>)> {
    let found = fuzzy_match(query, text)?;
    Some((found.score, char_indices_to_byte_ranges(text, &found.chars)))
}

/// Maps ascending char indices to merged byte ranges; indices past the end are dropped.
fn char_indices_to_byte_ranges(text: &str, indices: &[usize]) -> Vec<Range<usize>> {
    let mut wanted = indices.iter().copied().peekable();
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (char_index, (start, ch)) in text.char_indices().enumerate() {
        match wanted.peek() {
            Some(&next) if next == char_index => {
                wanted.next();
            }
            Some(_) => continue,
            None => break,
        }
        let end = start + ch.len_utf8();
        match ranges.last_mut() {
            Some(prev) if prev.end == start => prev.end = end,
            _ => ranges.push(start..end),
        }
    }
    ranges
}

/// Renders single-line truncated text with color + underline highlights only (never changing
/// font weight, family, or character spacing so text metrics remain identical).
pub(crate) fn highlighted_text(
    text: impl Into<SharedString>,
    ranges: &[Range<usize>],
    theme: &Theme,
) -> AnyElement {
    let text = text.into();
    let clean = sanitize_highlight_ranges(text.as_ref(), ranges);
    if clean.is_empty() {
        return div().min_w_0().truncate().child(text).into_any_element();
    }
    let highlight = HighlightStyle {
        color: Some(theme.accent_text),
        underline: Some(UnderlineStyle {
            thickness: px(1.0),
            color: Some(theme.accent_text),
            wavy: false,
        }),
        ..HighlightStyle::default()
    };
    let styled = StyledText::new(text).with_highlights(clean.into_iter().map(|r| (r, highlight)));
    div().min_w_0().truncate().child(styled).into_any_element()
}

/// Computes `(modal_width, modal_max_height, top_padding)` matching `overlays.css` proportions.
pub(crate) fn modal_dimensions(viewport: Size<Pixels>, wide: bool) -> (Pixels, Pixels, Pixels) {
    let vw = f32::from(viewport.width);
    let vh = f32::from(viewport.height);
    let target_w = if wide { 900.0 } else { 640.0 };
    let width = (vw - 32.0).clamp(280.0, target_w);
    let max_height = (vh * 0.76).max(240.0);
    let top_pad = (vh * 0.10).clamp(16.0, 110.0);
    (px(width), px(max_height), px(top_pad))
}

/// Formats a past timestamp relative to `now_ms` (`now`, `2m`, `1h`, `yesterday`, `3d`).
pub(crate) fn format_age_ago(ts_ms: u64, now_ms: u64) -> String {
    if ts_ms == 0 {
        return "—".to_owned();
    }
    let delta_secs = now_ms.saturating_sub(ts_ms) / 1_000;
    if delta_secs < 60 {
        t!("overlay-time-now")
    } else if delta_secs < 3_600 {
        t!("overlay-time-minutes-short", count = delta_secs / 60)
    } else if delta_secs < 86_400 {
        t!("overlay-time-hours-short", count = delta_secs / 3_600)
    } else if delta_secs < 172_800 {
        t!("overlay-time-yesterday")
    } else if delta_secs < 2_592_000 {
        t!("overlay-time-days-short", count = delta_secs / 86_400)
    } else if delta_secs < 31_536_000 {
        t!("overlay-time-months-short", count = delta_secs / 2_592_000)
    } else {
        t!("overlay-time-years-short", count = delta_secs / 31_536_000)
    }
}

/// Replaces `$HOME` with `~` for compact display of project paths.
pub(crate) fn short_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
        && let Some(rel) = raw.strip_prefix(&home)
    {
        if rel.is_empty() {
            return "~".to_owned();
        }
        if let Some(sub) = rel.strip_prefix('/') {
            return format!("~/{sub}");
        }
    }
    raw.into_owned()
}

#[cfg(test)]
#[path = "common_tests.rs"]
mod common_tests;
