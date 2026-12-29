//! Prune callout and chunk inspection table for [`super::ContextView`].

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, div, pattern_slash, px, relative};
use pled_harness_i18n::t;

use crate::icons::{bolt_icon, scissors_icon};
use crate::theme::Theme;
use crate::widgets::{Button, SegmentedControl, SegmentedOption};

use super::context::ContextView;
use super::context_logic::{ChunkSortOrder, ContextBreakpoint, ContextChunk};
use super::context_math::{format_tokens_short, sort_chunks};

pub(super) fn render_callout(
    view: &ContextView,
    pending_prune: u64,
    theme: &Theme,
    cx: &mut Context<ContextView>,
) -> AnyElement {
    let entity_id = cx.entity_id();
    let has_chunks = !view.snapshot.chunks.is_empty();
    let any_kept = view
        .snapshot
        .chunks
        .iter()
        .any(|c| c.prune_mark.as_ref().is_some_and(|m| m.kept_by_user));

    let quiet = pending_prune == 0;
    let (border_color, bg_color, icon_color) = if quiet {
        (theme.line, theme.surface, theme.fg_dim)
    } else {
        (theme.accent_line, theme.accent_soft, theme.accent_text)
    };

    let mut body_children: Vec<AnyElement> = if pending_prune > 0 {
        let rewrite_tokens = view
            .snapshot
            .cache_rewrite_estimate_tokens
            .map(format_tokens_short);

        vec![
            div()
                .text_size(theme.font_sizes.fs_13)
                .text_color(theme.fg_strong)
                .child(t!(
                    "settings-context-callout-flagged",
                    tokens = format_tokens_short(pending_prune)
                ))
                .into_any_element(),
            div()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(match rewrite_tokens {
                    Some(tokens) => t!(
                        "settings-context-callout-heuristic-rewrite",
                        tokens = tokens
                    ),
                    None => t!("settings-context-callout-heuristic"),
                })
                .into_any_element(),
        ]
    } else if has_chunks {
        let msg = if any_kept {
            t!("settings-context-callout-all-kept")
        } else {
            t!("settings-context-callout-nothing-flagged")
        };
        vec![
            div()
                .text_size(theme.font_sizes.fs_13)
                .text_color(theme.fg_dim)
                .child(msg)
                .into_any_element(),
        ]
    } else {
        vec![
            div()
                .text_size(theme.font_sizes.fs_13)
                .text_color(theme.fg_dim)
                .child(t!("settings-context-callout-empty"))
                .into_any_element(),
        ]
    };
    if let Some(note) = &view.snapshot.pruned_earlier_note {
        body_children.push(
            div()
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_faint)
                .child(t!(
                    "settings-context-callout-pruned-earlier",
                    note = note.to_string()
                ))
                .into_any_element(),
        );
    }
    let body = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(200.0))
        .gap(theme.spacing.s4)
        .children(body_children);

    let actions = if pending_prune > 0 {
        Some(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .flex_shrink_0()
                .gap(theme.spacing.s6)
                .child(
                    Button::new(
                        ("ctx-prune-now", entity_id),
                        t!("settings-context-button-prune-now"),
                    )
                    .small()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.emit_prune_now(cx);
                    })),
                )
                .child(
                    Button::new(
                        ("ctx-keep-all", entity_id),
                        t!("settings-context-button-keep-all"),
                    )
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.keep_all(cx);
                    })),
                ),
        )
    } else if any_kept {
        Some(
            div().flex_shrink_0().child(
                Button::new(
                    ("ctx-allow-all", entity_id),
                    t!("settings-context-button-allow-all-pruning"),
                )
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, _window, cx| {
                    this.allow_all_pruning(cx);
                })),
            ),
        )
    } else {
        None
    };

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_start()
        .gap(theme.spacing.s12)
        .px(theme.spacing.s16)
        .py(theme.spacing.s12)
        .border(theme.borders.thin)
        .border_color(border_color)
        .rounded(theme.radii.md)
        .bg(bg_color)
        .child(
            div()
                .pt(theme.spacing.s2)
                .flex_shrink_0()
                .child(scissors_icon(icon_color, px(16.0))),
        )
        .child(body)
        .children(actions)
        .into_any_element()
}

pub(super) fn render_chunk_table(
    view: &ContextView,
    narrow: bool,
    theme: &Theme,
    cx: &mut Context<ContextView>,
) -> AnyElement {
    let entity_id = cx.entity_id();
    let chunks = &view.snapshot.chunks;
    if chunks.is_empty() {
        return div()
            .px(theme.spacing.s16)
            .py(theme.spacing.s16)
            .border(theme.borders.thin)
            .border_color(theme.line)
            .rounded(theme.radii.md)
            .bg(theme.surface)
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg_dim)
            .child(t!("settings-context-chunks-empty"))
            .into_any_element();
    }

    let sorted = sort_chunks(chunks, view.sort_order);
    let max_tokens = sorted.iter().map(|c| c.tokens).max().unwrap_or(1).max(1);
    let sort_options: Vec<SegmentedOption<ChunkSortOrder>> = ChunkSortOrder::ALL
        .into_iter()
        .map(|o| SegmentedOption::new(o, o.label()))
        .collect();

    let table_rows = build_chunk_rows_with_breakpoints(
        &sorted,
        &view.snapshot.breakpoints,
        view.sort_order,
        max_tokens,
        narrow,
        theme,
        cx,
    );

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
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
                        .text_size(theme.font_sizes.fs_12)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_dim)
                        .child(t!("settings-context-chunks-heading", count = sorted.len())),
                )
                .child(
                    SegmentedControl::new(
                        ("ctx-chunk-sort", entity_id),
                        sort_options,
                        view.sort_order,
                    )
                    .on_change(cx.listener(|this, next, _window, cx| {
                        this.set_sort_order(*next, cx);
                    })),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .border(theme.borders.thin)
                .border_color(theme.line)
                .rounded(theme.radii.md)
                .overflow_hidden()
                .children(table_rows),
        )
        .into_any_element()
}

fn build_chunk_rows_with_breakpoints(
    sorted: &[ContextChunk],
    breakpoints: &[ContextBreakpoint],
    sort_order: ChunkSortOrder,
    max_tokens: u64,
    narrow: bool,
    theme: &Theme,
    cx: &mut Context<ContextView>,
) -> Vec<AnyElement> {
    let mut rows: Vec<AnyElement> = Vec::new();
    let mut bps: Vec<&ContextBreakpoint> = breakpoints.iter().collect();
    bps.sort_by_key(|b| b.at_tokens);
    let latest_bp_at = bps.last().map(|b| b.at_tokens);

    if sort_order == ChunkSortOrder::Conversation && !bps.is_empty() {
        let mut bp_idx = 0usize;
        let mut acc_tokens = 0u64;
        for (ix, chunk) in sorted.iter().enumerate() {
            while bp_idx < bps.len() && acc_tokens >= bps[bp_idx].at_tokens {
                rows.push(render_breakpoint_row(
                    bps[bp_idx],
                    latest_bp_at == Some(bps[bp_idx].at_tokens),
                    theme,
                ));
                bp_idx += 1;
            }
            let not_cached_yet = !chunk.cached && latest_bp_at.is_some_and(|at| acc_tokens >= at);
            rows.push(render_chunk_row(
                ix,
                chunk,
                max_tokens,
                not_cached_yet,
                ix > 0,
                narrow,
                theme,
                cx,
            ));
            acc_tokens = acc_tokens.saturating_add(chunk.tokens);
        }
        while bp_idx < bps.len() {
            rows.push(render_breakpoint_row(
                bps[bp_idx],
                latest_bp_at == Some(bps[bp_idx].at_tokens),
                theme,
            ));
            bp_idx += 1;
        }
    } else {
        for (ix, chunk) in sorted.iter().enumerate() {
            rows.push(render_chunk_row(
                ix,
                chunk,
                max_tokens,
                !chunk.cached,
                ix > 0,
                narrow,
                theme,
                cx,
            ));
        }
    }
    rows
}

fn render_breakpoint_row(bp: &ContextBreakpoint, is_latest: bool, theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s8)
        .min_h(px(30.0))
        .px(theme.spacing.s12)
        .bg(theme.bg_side)
        .border_t(theme.borders.thin)
        .border_b(theme.borders.thin)
        .border_color(theme.line_strong)
        .text_size(theme.font_sizes.fs_12)
        .text_color(theme.fg_strong)
        .child(bolt_icon(theme.cyan, px(13.0)))
        .child(bp.label.clone())
        .when_some(bp.note.clone(), |this, note| {
            this.child(
                div()
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_dim)
                    .child(note),
            )
        })
        .child(div().flex_1())
        .when(is_latest, |this| {
            this.child(
                div()
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_dim)
                    .child(t!("settings-context-breakpoint-latest-hint")),
            )
        })
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_chunk_row(
    ix: usize,
    chunk: &ContextChunk,
    max_tokens: u64,
    not_cached_yet: bool,
    top_border: bool,
    narrow: bool,
    theme: &Theme,
    cx: &mut Context<ContextView>,
) -> AnyElement {
    let pending = chunk.is_pending_prune();
    let kept_by_user = chunk.prune_mark.as_ref().is_some_and(|m| m.kept_by_user);
    let chunk_id = chunk.id.clone();

    let subtitle: Option<(String, bool)> = if let Some(mark) = &chunk.prune_mark {
        if mark.kept_by_user {
            Some((
                t!(
                    "settings-context-chunk-flagged-kept",
                    reason = mark.reason.to_string()
                ),
                false,
            ))
        } else {
            Some((
                t!(
                    "settings-context-chunk-flagged-heuristic",
                    reason = mark.reason.to_string()
                ),
                true,
            ))
        }
    } else {
        chunk.note.as_ref().map(|n| (n.to_string(), false))
    };

    let mini_bar_frac = (chunk.tokens as f64 / max_tokens as f64).clamp(0.03, 1.0) as f32;

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s12)
        .min_h(px(40.0))
        .px(theme.spacing.s12)
        .py(theme.spacing.s6)
        .when(top_border, |this| {
            this.border_t(theme.borders.thin).border_color(theme.line)
        })
        .when(pending, |this| this.bg(theme.red_soft))
        .child(
            div()
                .relative()
                .size(px(10.0))
                .flex_shrink_0()
                .rounded(theme.radii.xs)
                .bg(chunk.kind.color(theme))
                .overflow_hidden()
                .when(pending, |this| {
                    this.child(div().absolute().inset_0().bg(pattern_slash(
                        theme.red.opacity(0.8),
                        1.5,
                        5.5,
                    )))
                })
                .when(!pending && chunk.cached, |this| {
                    this.child(div().absolute().inset_0().bg(pattern_slash(
                        theme.cyan.opacity(0.45),
                        1.25,
                        5.0,
                    )))
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(1.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s6)
                        .text_size(theme.font_sizes.fs_13)
                        .text_color(theme.fg_strong)
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(crate::transcript::cells::single_line_label(&chunk.label)),
                        )
                        .when(not_cached_yet, |this| {
                            this.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(theme.font_sizes.fs_11)
                                    .text_color(theme.fg_faint)
                                    .child(t!("settings-context-chunk-not-cached")),
                            )
                        }),
                )
                .when_some(subtitle, |this, (text, is_red)| {
                    this.child(
                        div()
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(if is_red { theme.red } else { theme.fg_dim })
                            .truncate()
                            .child(text),
                    )
                }),
        )
        .child(
            div()
                .w(px(if narrow { 48.0 } else { 56.0 }))
                .flex_shrink_0()
                .text_right()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg)
                .child(format_tokens_short(chunk.tokens)),
        )
        .when(!narrow, |row| {
            row.child(
                div()
                    .w(px(80.0))
                    .h(px(4.0))
                    .flex_shrink_0()
                    .rounded(theme.radii.xs)
                    .bg(theme.line)
                    .overflow_hidden()
                    .child(div().h_full().w(relative(mini_bar_frac)).bg(theme.fg_dim)),
            )
        })
        .when(!narrow || chunk.has_prune_mark(), |row| {
            row.child(
                div()
                    .when(!narrow, |d| d.w(px(112.0)))
                    .flex_shrink_0()
                    .flex()
                    .justify_end()
                    .when(chunk.has_prune_mark(), |this| {
                        this.child(
                            Button::new(
                                ("ctx-chunk-keep", ix),
                                if kept_by_user {
                                    t!("settings-context-button-allow-pruning")
                                } else {
                                    t!("settings-context-button-keep")
                                },
                            )
                            .ghost()
                            .small()
                            .on_click(cx.listener(
                                move |this, _, _window, cx| {
                                    this.toggle_keep(chunk_id.clone(), !kept_by_user, cx);
                                },
                            )),
                        )
                    }),
            )
        })
        .into_any_element()
}
