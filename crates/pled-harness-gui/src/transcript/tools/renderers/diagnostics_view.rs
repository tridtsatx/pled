//! Renderer for `cargo build`, `cargo check`, and `cargo clippy` diagnostics.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ElementId, FontFeatures, FontWeight, HighlightStyle, Hsla, ScrollHandle,
    StyledText, Window, div, px,
};
use pled_harness_i18n::t;
use pled_harness_render::syntax::{Lang, Lexer};

use crate::icons::{alert_triangle_icon, bulb_icon, check_icon, x_icon};
use crate::theme::ActiveTheme as _;
use crate::widgets::code_block::line_syntax_highlights;
use crate::widgets::scrollbar::Scrollbar;
use crate::widgets::{Chip, ChipTone};

use super::super::parsers::{DiagnosticItem, DiagnosticLevel, DiagnosticsView, SnippetLine};
use super::{stat_badge, summary_bar, truncated_notice};

const MAX_RENDERED_DIAGNOSTICS: usize = 40;

pub(super) fn render_diagnostics_view(
    id: &ElementId,
    v: &DiagnosticsView,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme().clone();
    let mut left = Vec::new();
    if v.error_count > 0 {
        left.push(stat_badge(
            x_icon(theme.red, px(14.0)),
            t!("transcript-diagnostics-errors", count = v.error_count),
            theme.red,
            cx,
        ));
    }
    if v.warning_count > 0 {
        left.push(stat_badge(
            alert_triangle_icon(theme.yellow, px(14.0)),
            t!("transcript-diagnostics-warnings", count = v.warning_count),
            theme.yellow,
            cx,
        ));
    }
    if v.error_count == 0 && v.warning_count == 0 {
        left.push(stat_badge(
            check_icon(theme.green, px(14.0)),
            t!("transcript-diagnostics-clean"),
            theme.green,
            cx,
        ));
    }
    if let Some(note) = &v.note {
        left.push(
            div()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(note.clone())
                .into_any_element(),
        );
    }
    if v.truncated {
        left.push(
            Chip::new(t!("transcript-chip-truncated"))
                .tone(ChipTone::Yellow)
                .into_any_element(),
        );
    }

    let right = v
        .duration
        .clone()
        .map(|dur| {
            vec![
                div()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_faint)
                    .child(dur)
                    .into_any_element(),
            ]
        })
        .unwrap_or_default();

    let total_items = v.items.len();
    let shown_items: Vec<AnyElement> = v
        .items
        .iter()
        .take(MAX_RENDERED_DIAGNOSTICS)
        .enumerate()
        .map(|(ix, item)| render_diagnostic_item(id, ix, item, window, cx))
        .collect();
    let omitted = total_items.saturating_sub(MAX_RENDERED_DIAGNOSTICS);

    div()
        .flex()
        .flex_col()
        .w_full()
        .child(summary_bar(left, right, cx))
        .children(shown_items)
        .when(omitted > 0, |this| {
            this.child(truncated_notice(
                t!("transcript-diagnostics-omitted", count = omitted),
                cx,
            ))
        })
        .into_any_element()
}

fn render_diagnostic_item(
    parent_id: &ElementId,
    ix: usize,
    d: &DiagnosticItem,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme().clone();
    let (tone, level_label, accent_color) = match d.level {
        DiagnosticLevel::Error => (
            ChipTone::Red,
            t!("transcript-diagnostics-level-error"),
            theme.red,
        ),
        DiagnosticLevel::Warning => (
            ChipTone::Yellow,
            t!("transcript-diagnostics-level-warning"),
            theme.yellow,
        ),
        DiagnosticLevel::Note => (
            ChipTone::Cyan,
            t!("transcript-diagnostics-level-note"),
            theme.cyan,
        ),
        DiagnosticLevel::Help => (
            ChipTone::Neutral,
            t!("transcript-diagnostics-level-help"),
            theme.fg_dim,
        ),
    };

    let loc = d.file.as_ref().map(|file| match (d.line, d.column) {
        (Some(line), Some(col)) => format!("{file}:{line}:{col}"),
        (Some(line), None) => format!("{file}:{line}"),
        _ => file.clone(),
    });

    let snippet_el = d.snippet.as_ref().map(|snip| {
        let x_scroll = window
            .use_keyed_state((parent_id.clone(), format!("diag-x-{ix}")), cx, |_, _| {
                ScrollHandle::new()
            })
            .read(cx)
            .clone();
        render_diagnostic_snippet(parent_id, ix, &snip.lines, accent_color, x_scroll, cx)
    });

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s4)
        .px(theme.spacing.s12)
        .py(theme.spacing.s8)
        .when(ix > 0, |this| {
            this.border_t(theme.borders.thin).border_color(theme.line)
        })
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(theme.spacing.s8)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(theme.spacing.s8)
                        .min_w_0()
                        .child(Chip::new(level_label).tone(tone))
                        .child(
                            div()
                                .min_w_0()
                                .text_size(theme.font_sizes.fs_13)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.fg_strong)
                                .child(d.message.clone()),
                        ),
                )
                .when_some(d.code.clone(), |this, code| {
                    this.child(
                        div()
                            .flex_shrink_0()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(code),
                    )
                }),
        )
        .when_some(loc, |this, loc_str| {
            this.child(
                div()
                    .w_full()
                    .min_w_0()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.cyan)
                    .child(loc_str),
            )
        })
        .children(snippet_el)
        .children(d.helps.iter().map(|help| {
            div()
                .flex()
                .flex_row()
                .items_start()
                .w_full()
                .min_w_0()
                .gap(theme.spacing.s6)
                .pt(theme.spacing.s2)
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg)
                .child(div().flex_shrink_0().child(bulb_icon(theme.cyan, px(13.0))))
                .child(div().flex_1().min_w_0().child(help.clone()))
        }))
        .children(d.notes.iter().map(|note| {
            div()
                .w_full()
                .min_w_0()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_dim)
                .child(t!("transcript-diagnostics-note", note = note))
        }))
        .into_any_element()
}

fn render_diagnostic_snippet(
    parent_id: &ElementId,
    ix: usize,
    lines: &[SnippetLine],
    accent_color: Hsla,
    x_scroll: ScrollHandle,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme().clone();
    let mut lexer = Lexer::for_lang(Lang::Rust);
    let mut rows = Vec::new();

    for line in lines {
        let ln_label = line
            .line_number
            .map(|n| format!("{n}"))
            .unwrap_or_else(|| "…".to_owned());
        let tokens = if line.line_number.is_some() {
            lexer.lex_line(&line.text)
        } else {
            Vec::new()
        };
        let code_text = if line.text.is_empty() {
            " ".to_owned()
        } else {
            line.text.clone()
        };
        let highlights = line_syntax_highlights(code_text.len(), &tokens, &theme);

        rows.push(
            div()
                .flex()
                .flex_row()
                .items_center()
                .min_h(px(19.0))
                .child(
                    div()
                        .w(px(42.0))
                        .pr(theme.spacing.s12)
                        .flex()
                        .justify_end()
                        .flex_shrink_0()
                        .text_color(theme.fg_faint)
                        .text_size(theme.font_sizes.fs_11)
                        .child(ln_label),
                )
                .child(StyledText::new(code_text).with_highlights(highlights)),
        );

        for mark in &line.marks {
            let span_len = mark.to_col.saturating_sub(mark.from_col).max(1);
            let ch = if mark.is_primary { "^" } else { "-" };
            let pad = " ".repeat(mark.from_col);
            let under = ch.repeat(span_len);
            let underline_str = format!("{pad}{under}");
            let mark_color = if mark.is_primary {
                accent_color
            } else {
                theme.cyan
            };
            let hl = vec![(
                mark.from_col..mark.from_col + span_len,
                HighlightStyle {
                    color: Some(mark_color),
                    font_weight: Some(FontWeight::SEMIBOLD),
                    ..HighlightStyle::default()
                },
            )];

            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .min_h(px(16.0))
                    .child(div().w(px(42.0)).flex_shrink_0())
                    .child(StyledText::new(underline_str).with_highlights(hl))
                    .when_some(mark.label.clone(), |this, label| {
                        this.child(
                            div()
                                .pl(theme.spacing.s6)
                                .text_color(mark_color)
                                .text_size(theme.font_sizes.fs_11)
                                .child(label),
                        )
                    }),
            );
        }
    }

    div()
        .relative()
        .w_full()
        .rounded(theme.radii.sm)
        .bg(theme.bg_side)
        .overflow_hidden()
        .child(
            div()
                .id((parent_id.clone(), format!("snip-scroll-{ix}")))
                .flex()
                .flex_row()
                .w_full()
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(&x_scroll)
                .on_scroll(crate::widgets::scrollbar::contain_scroll_x(
                    x_scroll.clone(),
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .min_w_full()
                        .py(theme.spacing.s6)
                        .pr(theme.spacing.s12)
                        .font_family(theme.fonts.mono.clone())
                        .font_features(FontFeatures::disable_ligatures())
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg)
                        .whitespace_nowrap()
                        .children(rows),
                ),
        )
        .child(Scrollbar::horizontal(
            (parent_id.clone(), format!("snip-bar-{ix}")),
            x_scroll,
        ))
        .into_any_element()
}
