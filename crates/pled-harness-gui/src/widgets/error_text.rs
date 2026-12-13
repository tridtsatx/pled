//! Shared error-text sanitizer and expandable-details widget used across toasts,
//! inline transcript notices, Settings/login errors, and first-run banners.

use std::borrow::Cow;

use gpui::prelude::*;
use gpui::{
    App, ElementId, FontWeight, Hsla, IntoElement, MouseButton, Pixels, RenderOnce, SharedString,
    Window, div,
};
pub use pled_harness_app::error_text::{ErrorKind, HeadlineKind};
use pled_harness_app::error_text::{
    ErrorSummary, extract_json_message, format_error, strip_prefix_ci,
};
use pled_harness_i18n::t;

use crate::theme::ActiveTheme as _;

use super::error_html::{looks_like_html, strip_html};

/// Maximum characters kept in the one-line error summary before truncating with `…`.
pub const ERROR_SUMMARY_MAX_CHARS: usize = 160;

/// Maximum UTF-8 bytes retained in the expandable cleaned details body (~4 KiB).
pub const ERROR_DETAILS_MAX_BYTES: usize = 4096;

/// Display-safe error representation split into a concise one-line summary, optional
/// expandable cleaned details, optional actionable hint, and the shared [`ErrorKind`]
/// classification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormattedError {
    pub summary: String,
    /// Present only when the cleaned full text carries more information than `summary`,
    /// capped at [`ERROR_DETAILS_MAX_BYTES`] bytes on a UTF-8 char boundary.
    pub details: Option<String>,
    pub kind: ErrorKind,
    /// Actionable next step for the user when `summary` does not already include one.
    pub hint: Option<String>,
}

/// Cleans an arbitrary raw error string (including wrapped `turn failed: request failed:`
/// chains, JSON payloads, raw HTML error pages, or multi-KB bodies) into a concise one-line
/// summary (≤ ~160 chars) plus optional expandable details (≤ ~4 KB) and [`ErrorKind`].
///
/// Short plain-text errors without wrappers, JSON, or HTML are returned unchanged with
/// `details: None`.
pub fn format_error_text(raw: &str) -> FormattedError {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return FormattedError {
            summary: t!("transcript-error-unknown"),
            details: None,
            kind: ErrorKind::Other,
            hint: None,
        };
    }

    if has_turn_or_request_chain(trimmed) {
        return format_wrapped_chain(trimmed);
    }

    if looks_like_html(trimmed) {
        let cleaned = collapse_whitespace(&strip_html(trimmed));
        if cleaned.is_empty() {
            return FormattedError {
                summary: t!("transcript-error-unknown"),
                details: None,
                kind: ErrorKind::Other,
                hint: None,
            };
        }
        if has_turn_or_request_chain(&cleaned) {
            return format_wrapped_chain(&cleaned);
        }
        let shared = classify_shared(&cleaned);
        let (capped_details, _) = truncate_utf8_bytes(&cleaned, ERROR_DETAILS_MAX_BYTES);
        let summary = extract_summary(&cleaned, ERROR_SUMMARY_MAX_CHARS);
        let details = (capped_details != summary).then_some(capped_details);
        return FormattedError {
            summary,
            details,
            kind: shared.kind,
            hint: shared.hint,
        };
    }

    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        let extracted = extract_json_message(trimmed);
        if extracted != trimmed {
            let cleaned_msg = collapse_whitespace(&extracted);
            let shared = classify_shared(&cleaned_msg);
            let summary = extract_summary(&cleaned_msg, ERROR_SUMMARY_MAX_CHARS);
            let raw_cleaned = collapse_whitespace(trimmed);
            let (capped_details, _) = truncate_utf8_bytes(&raw_cleaned, ERROR_DETAILS_MAX_BYTES);
            let details = (capped_details != summary).then_some(capped_details);
            return FormattedError {
                summary,
                details,
                kind: shared.kind,
                hint: shared.hint,
            };
        }
    }

    let cleaned = collapse_whitespace(trimmed);
    if cleaned.is_empty() {
        return FormattedError {
            summary: t!("transcript-error-unknown"),
            details: None,
            kind: ErrorKind::Other,
            hint: None,
        };
    }

    let shared = classify_shared(trimmed);
    let (capped_details, was_capped) = truncate_utf8_bytes(&cleaned, ERROR_DETAILS_MAX_BYTES);

    // Short, non-HTML plain text without wrappers or overflow stays completely unchanged.
    if !was_capped && cleaned.chars().count() <= ERROR_SUMMARY_MAX_CHARS {
        return FormattedError {
            summary: cleaned,
            details: None,
            kind: shared.kind,
            hint: shared.hint,
        };
    }

    let summary = extract_summary(&cleaned, ERROR_SUMMARY_MAX_CHARS);
    let details = (capped_details != summary).then_some(capped_details);

    FormattedError {
        summary,
        details,
        kind: shared.kind,
        hint: shared.hint,
    }
}

fn has_turn_or_request_chain(text: &str) -> bool {
    if strip_prefix_ci(text, "turn failed:").is_some() {
        return true;
    }
    let Some(after_req) = strip_prefix_ci(text, "request failed:")
        .or_else(|| strip_single_request_failed_status(text))
    else {
        return false;
    };
    let rest = after_req.trim();
    strip_prefix_ci(rest, "request failed:").is_some()
        || strip_prefix_ci(rest, "request failed (").is_some()
        || rest.starts_with('{')
        || rest.starts_with('[')
        || looks_like_html(rest)
}

fn strip_single_request_failed_status(text: &str) -> Option<&str> {
    let rest = strip_prefix_ci(text, "request failed (")?;
    let close = rest.find("):")?;
    let code = &rest[..close];
    if code.is_empty() || !code.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(rest[close + 2..].trim())
}

fn classify_shared(text: &str) -> ErrorSummary {
    let summary = format_error(text);
    if summary.kind == ErrorKind::Other
        && summary.status.is_none()
        && strip_prefix_ci(text, "turn failed:").is_none()
    {
        return format_error(&format!("turn failed: {text}"));
    }
    summary
}

fn format_wrapped_chain(trimmed: &str) -> FormattedError {
    let parse_input = if strip_prefix_ci(trimmed, "turn failed:").is_some() {
        Cow::Borrowed(trimmed)
    } else {
        Cow::Owned(format!("turn failed: {trimmed}"))
    };
    let shared = format_error(&parse_input);

    let detail_was_html = looks_like_html(&shared.detail);
    let detail_clean = if detail_was_html {
        collapse_whitespace(&strip_html(&shared.detail))
    } else {
        collapse_whitespace(&shared.detail)
    };

    let summary = format_summary_line(&shared, &detail_clean);

    let raw_for_details = if detail_was_html {
        if detail_clean.is_empty() {
            shared.headline.clone()
        } else {
            format!("{}: {detail_clean}", shared.headline)
        }
    } else {
        collapse_whitespace(trimmed)
    };
    let (capped_details, _) = truncate_utf8_bytes(&raw_for_details, ERROR_DETAILS_MAX_BYTES);
    let details = (capped_details != summary).then_some(capped_details);

    FormattedError {
        summary,
        details,
        kind: shared.kind,
        hint: shared.hint,
    }
}

fn format_summary_line(shared: &ErrorSummary, detail_clean: &str) -> String {
    if detail_clean.is_empty() {
        return truncate_chars(&shared.headline, ERROR_SUMMARY_MAX_CHARS);
    }
    if shared.kind == ErrorKind::RegionBlocked {
        return extract_summary(detail_clean, ERROR_SUMMARY_MAX_CHARS);
    }
    if let Some(status) = shared.status
        && shared.headline_kind == HeadlineKind::Http
    {
        let suffix = format!(" ({status})");
        let max_detail = ERROR_SUMMARY_MAX_CHARS.saturating_sub(suffix.chars().count());
        let detail_summary = extract_summary(detail_clean, max_detail);
        return if detail_mentions_status(&detail_summary, status) {
            extract_summary(detail_clean, ERROR_SUMMARY_MAX_CHARS)
        } else {
            format!("{detail_summary}{suffix}")
        };
    }
    let prefix = format!("{} · ", shared.headline);
    let max_detail = ERROR_SUMMARY_MAX_CHARS.saturating_sub(prefix.chars().count());
    if max_detail >= 24 {
        let detail_summary = extract_summary(detail_clean, max_detail);
        format!("{prefix}{detail_summary}")
    } else {
        truncate_chars(&shared.headline, ERROR_SUMMARY_MAX_CHARS)
    }
}

fn detail_mentions_status(detail: &str, status: u16) -> bool {
    let code = status.to_string();
    detail.starts_with(&format!("{code}:"))
        || detail.starts_with(&format!("{code} "))
        || detail.contains(&format!("({code})"))
}

fn collapse_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// Extracts status + first sentence, truncated cleanly to `max_chars` characters.
fn extract_summary(cleaned: &str, max_chars: usize) -> String {
    let first_sentence = match find_first_sentence_end(cleaned) {
        Some(end) => cleaned[..end].trim(),
        None => cleaned,
    };
    truncate_chars(first_sentence, max_chars)
}

fn find_first_sentence_end(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    for (idx, ch) in text.char_indices() {
        if !matches!(ch, '.' | '!' | '?') {
            continue;
        }
        let end = idx + ch.len_utf8();
        let at_end = end == text.len();
        let followed_by_space = bytes.get(end).is_some_and(u8::is_ascii_whitespace);
        if !at_end && !followed_by_space {
            continue;
        }
        // Skip tiny leading prefixes like "403." or "v1." or "e.g." (< 12 chars unless `!`/`?`).
        if ch == '.' && idx < 12 && !at_end {
            continue;
        }
        return Some(end);
    }
    None
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut cut = text
        .char_indices()
        .nth(keep)
        .map_or(text.len(), |(idx, _)| idx);
    // Prefer snapping back to the last word boundary when it keeps at least half the summary.
    if let Some(space) = text[..cut].rfind(' ')
        && space >= cut / 2
    {
        cut = space;
    }
    let mut out = text[..cut].trim_end().to_owned();
    out.push('…');
    out
}

fn truncate_utf8_bytes(text: &str, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text.to_owned(), false);
    }
    let ellipsis = "…";
    let mut cut = max_bytes.saturating_sub(ellipsis.len());
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    let mut out = text[..cut].trim_end().to_owned();
    out.push_str(ellipsis);
    (out, true)
}

/// Shared GPUI error text element showing a clean one-line summary with an optional
/// expandable `"Details"` disclosure holding up to ~4 KB of cleaned text.
#[derive(IntoElement)]
pub struct ErrorText {
    id: ElementId,
    formatted: FormattedError,
    prefix: Option<SharedString>,
    color: Option<Hsla>,
    detail_color: Option<Hsla>,
    text_size: Option<Pixels>,
}

impl ErrorText {
    /// Creates an [`ErrorText`] by sanitizing `raw` through [`format_error_text`].
    pub fn new(id: impl Into<ElementId>, raw: &str) -> Self {
        Self {
            id: id.into(),
            formatted: format_error_text(raw),
            prefix: None,
            color: None,
            detail_color: None,
            text_size: None,
        }
    }

    /// Prepends a static label before the formatted summary (e.g. `"needs attention · "`).
    pub fn prefix(mut self, prefix: impl Into<SharedString>) -> Self {
        self.prefix = Some(prefix.into());
        self
    }

    /// Sets the summary text colour (defaults to `theme.red`).
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    /// Sets the expanded details text colour (defaults to `theme.fg_dim`).
    pub fn detail_color(mut self, color: Hsla) -> Self {
        self.detail_color = Some(color);
        self
    }

    /// Sets the summary font size (defaults to `theme.font_sizes.fs_12`).
    pub fn text_size(mut self, size: Pixels) -> Self {
        self.text_size = Some(size);
        self
    }
}

impl RenderOnce for ErrorText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let fg = self.color.unwrap_or(theme.red);
        let detail_fg = self.detail_color.unwrap_or(theme.fg_dim);
        let size = self.text_size.unwrap_or(theme.font_sizes.fs_12);

        let summary_line = match self.prefix {
            Some(pref) => format!("{pref}{}", self.formatted.summary),
            None => self.formatted.summary,
        };
        let hint = self.formatted.hint;

        let Some(details) = self.formatted.details else {
            return div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(theme.spacing.s4)
                .font_family(theme.fonts.ui.clone())
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_size(size)
                        .text_color(fg)
                        .child(summary_line),
                )
                .when_some(hint, |this, hint| {
                    this.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(detail_fg)
                            .child(hint),
                    )
                })
                .into_any_element();
        };

        let expanded_state =
            window.use_keyed_state((self.id.clone(), "err-expanded"), cx, |_, _| false);
        let expanded = *expanded_state.read(cx);
        let toggle_state = expanded_state;
        let toggle_label = if expanded {
            t!("transcript-error-hide-details")
        } else {
            t!("transcript-error-show-details")
        };

        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(theme.spacing.s4)
            .font_family(theme.fonts.ui.clone())
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(size)
                    .text_color(fg)
                    .child(summary_line),
            )
            .when_some(hint, |this, hint| {
                this.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(detail_fg)
                        .child(hint),
                )
            })
            .child(
                div()
                    .id((self.id, "details-toggle"))
                    .self_start()
                    .cursor_pointer()
                    .text_size(theme.font_sizes.fs_11)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.fg_dim)
                    .hover(|s| s.text_color(theme.fg_strong))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(move |_, _window, cx| {
                        toggle_state.update(cx, |open, cx| {
                            *open = !*open;
                            cx.notify();
                        });
                    })
                    .child(toggle_label),
            )
            .when(expanded, |this| {
                this.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .p(theme.spacing.s6)
                        .rounded(theme.radii.sm)
                        .border(theme.borders.thin)
                        .border_color(theme.line)
                        .bg(theme.surface)
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(detail_fg)
                        .child(details),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "error_text_tests.rs"]
mod error_text_tests;
