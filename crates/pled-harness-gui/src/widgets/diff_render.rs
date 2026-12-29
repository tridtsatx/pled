//! Internal unified and split diff pane renderers shared by [`super::diff::Diff`].

use std::collections::HashSet;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ElementId, Entity, FontFeatures, HighlightStyle, Hsla, Pixels, ScrollHandle,
    StyledText, combine_highlights, div, pattern_slash, px, transparent_black,
};
use pled_harness_i18n::t;

use crate::icons::chevron_icon;
use crate::theme::ActiveTheme as _;

use super::code_block::{
    FindHighlight, MAX_FIND_MATCHES, active_match_probe, find_match_ranges, line_syntax_highlights,
    merge_find_highlights,
};
use super::diff::DiffViewState;
use super::diff_model::{DiffBlock, DiffDocument, DiffRow, DiffRowKind, pair_rows_for_split};
use super::scrollbar::Scrollbar;

fn row_background(kind: DiffRowKind, cx: &App) -> Hsla {
    let theme = cx.theme();
    match kind {
        DiffRowKind::Context => transparent_black(),
        DiffRowKind::Add => theme.diff_add,
        DiffRowKind::Remove => theme.diff_del,
    }
}

fn row_gutter_fg(kind: DiffRowKind, cx: &App) -> Hsla {
    let theme = cx.theme();
    match kind {
        DiffRowKind::Context => theme.fg_faint,
        DiffRowKind::Add => theme.green,
        DiffRowKind::Remove => theme.red,
    }
}

fn row_sign(kind: DiffRowKind) -> &'static str {
    match kind {
        DiffRowKind::Add => "+",
        DiffRowKind::Remove => "-",
        DiffRowKind::Context => " ",
    }
}

fn format_line_no(num: Option<usize>) -> String {
    match num {
        Some(n) => format!("{n}"),
        None => String::new(),
    }
}

fn render_gutter_row(
    kind: DiffRowKind,
    line_numbers: &[Option<usize>],
    ln_col_w: Pixels,
    sign_w: Pixels,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex()
        .flex_row()
        .items_center()
        .h(cx.theme().components.diff.row_height)
        .bg(row_background(kind, cx))
        .font_family(theme.fonts.mono.clone())
        .text_size(theme.font_sizes.fs_11)
        .text_color(theme.fg_faint)
        .children(line_numbers.iter().map(|ln| {
            div()
                .w(ln_col_w)
                .pr(theme.spacing.s6)
                .flex()
                .justify_end()
                .child(format_line_no(*ln))
        }))
        .child(
            div()
                .w(sign_w)
                .flex()
                .justify_center()
                .text_color(row_gutter_fg(kind, cx))
                .child(row_sign(kind)),
        )
        .into_any_element()
}

fn build_code_line_content(
    row: &DiffRow,
    find: Option<&FindHighlight>,
    match_cursor: &mut usize,
    cx: &App,
) -> (AnyElement, Option<AnyElement>) {
    let theme = cx.theme();
    let mut probe: Option<AnyElement> = None;
    let text_el: AnyElement = if row.text.is_empty() {
        div().child(" ").into_any_element()
    } else {
        let syntax = line_syntax_highlights(row.text.len(), &row.tokens, theme);
        let base = if row.word_marks.is_empty() {
            syntax
        } else {
            let word_bg = match row.kind {
                DiffRowKind::Add => theme.diff_add_word,
                DiffRowKind::Remove => theme.diff_del_word,
                DiffRowKind::Context => transparent_black(),
            };
            let word_hl = row.word_marks.iter().cloned().map(|range| {
                (
                    range,
                    HighlightStyle {
                        background_color: Some(word_bg),
                        ..HighlightStyle::default()
                    },
                )
            });
            combine_highlights(syntax, word_hl).collect()
        };
        let highlights = if let Some(hl) = find {
            let (matches, _) = find_match_ranges(&row.text, hl.query.as_ref(), MAX_FIND_MATCHES);
            if matches.is_empty() {
                base
            } else {
                let active_local = hl.active_ordinal.and_then(|ord| {
                    (ord >= *match_cursor && ord < *match_cursor + matches.len())
                        .then(|| ord - *match_cursor)
                });
                if active_local.is_some()
                    && let Some(slot) = hl.active_bounds.clone()
                {
                    probe = Some(active_match_probe(slot));
                }
                *match_cursor += matches.len();
                merge_find_highlights(base, &matches, active_local, theme)
            }
        } else {
            base
        };
        StyledText::new(row.text.clone())
            .with_highlights(highlights)
            .into_any_element()
    };
    (text_el, probe)
}

fn render_code_line(
    row: &DiffRow,
    find: Option<&FindHighlight>,
    match_cursor: &mut usize,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let row_h = cx.theme().components.diff.row_height;
    let bg = row_background(row.kind, cx);
    let (text_el, probe) = build_code_line_content(row, find, match_cursor, cx);

    div()
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(row_h)
        .px(theme.spacing.s12)
        .bg(bg)
        .text_color(theme.fg)
        .child(text_el)
        .children(probe)
        .into_any_element()
}

fn render_wrapped_unified_row(
    row: &DiffRow,
    ln_col_w: Pixels,
    find: Option<&FindHighlight>,
    match_cursor: &mut usize,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let row_h = theme.components.diff.row_height;
    let bg = row_background(row.kind, cx);
    let (text_el, probe) = build_code_line_content(row, find, match_cursor, cx);

    let gutter = div()
        .flex()
        .flex_row()
        .items_start()
        .flex_shrink_0()
        .min_h(row_h)
        .bg(theme.surface)
        .border_r(theme.borders.thin)
        .border_color(theme.line)
        .child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .size_full()
                .bg(bg)
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_faint)
                .children([row.old_line, row.new_line].into_iter().map(|ln| {
                    div()
                        .w(ln_col_w)
                        .h(row_h)
                        .pr(theme.spacing.s6)
                        .flex()
                        .items_center()
                        .justify_end()
                        .child(format_line_no(ln))
                }))
                .child(
                    div()
                        .w(px(16.0))
                        .h(row_h)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(row_gutter_fg(row.kind, cx))
                        .child(row_sign(row.kind)),
                ),
        );

    let code = div()
        .relative()
        .flex_1()
        .min_w_0()
        .min_h(row_h)
        .px(theme.spacing.s8)
        .font_family(theme.fonts.mono.clone())
        .font_features(FontFeatures::disable_ligatures())
        .text_size(theme.components.diff.font_size)
        .line_height(row_h)
        .text_color(theme.fg)
        .child(text_el)
        .children(probe);

    div()
        .flex()
        .flex_row()
        .items_stretch()
        .w_full()
        .min_w_0()
        .bg(bg)
        .child(gutter)
        .child(code)
        .into_any_element()
}

fn render_expander_strip(
    id: ElementId,
    collapsed_id: usize,
    hidden_count: usize,
    show_label: bool,
    state: Entity<DiffViewState>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let label = t!("transcript-diff-hidden-lines", count = hidden_count);

    div()
        .id(id)
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s6)
        .w_full()
        .h(cx.theme().components.diff.row_height)
        .px(theme.spacing.s8)
        .bg(theme.surface)
        .border_t(theme.borders.thin)
        .border_b(theme.borders.thin)
        .border_color(theme.line)
        .text_size(theme.font_sizes.fs_11)
        .text_color(theme.fg_dim)
        .hover(|s| s.bg(theme.hover).text_color(theme.accent_text))
        .on_click(move |_event, _window, cx| {
            state.update(cx, |st, cx| {
                st.expanded_ids.insert(collapsed_id);
                cx.notify();
            });
        })
        .when(show_label, |this| {
            this.child(chevron_icon(true, theme.fg_faint, px(11.0)))
                .child(label)
        })
        .when(!show_label, |this| {
            this.justify_center()
                .text_color(theme.fg_faint)
                .child("···")
        })
        .into_any_element()
}

fn render_gutter_and_code_pane(
    id: &ElementId,
    pane_tag: &str,
    gutter_rows: Vec<AnyElement>,
    code_rows: Vec<AnyElement>,
    x_scroll: ScrollHandle,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let row_h = cx.theme().components.diff.row_height;

    let gutter = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .pb(px(8.0))
        .bg(theme.surface)
        .border_r(theme.borders.thin)
        .border_color(theme.line)
        .children(gutter_rows);

    let code_scroller = div()
        .id((id.clone(), format!("{pane_tag}-x-scroll")))
        .flex()
        .flex_row()
        .flex_1()
        .min_w_0()
        .overflow_x_scroll()
        .restrict_scroll_to_axis()
        .track_scroll(&x_scroll)
        .on_scroll(super::scrollbar::contain_scroll_x(x_scroll.clone()))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .min_w_full()
                .pb(px(8.0))
                .font_family(theme.fonts.mono.clone())
                .font_features(FontFeatures::disable_ligatures())
                .text_size(theme.components.diff.font_size)
                .line_height(row_h)
                .whitespace_nowrap()
                .children(code_rows),
        );

    let code_pane = div()
        .relative()
        .flex()
        .flex_row()
        .flex_1()
        .min_w_0()
        .child(code_scroller)
        .child(Scrollbar::horizontal(
            (id.clone(), format!("{pane_tag}-h-bar")),
            x_scroll,
        ));

    div()
        .flex()
        .flex_row()
        .flex_1()
        .min_w_0()
        .bg(theme.bg_side)
        .child(gutter)
        .child(code_pane)
        .into_any_element()
}

enum VisibleEntry<'a> {
    Line(&'a DiffRow),
    Expander { id: usize, count: usize },
}

enum SplitEntry<'a> {
    Pair {
        left: Option<&'a DiffRow>,
        right: Option<&'a DiffRow>,
    },
    Expander {
        id: usize,
        count: usize,
    },
}

fn collect_unified_entries<'a>(
    doc: &'a DiffDocument,
    expanded_ids: &HashSet<usize>,
) -> Vec<VisibleEntry<'a>> {
    let mut entries = Vec::new();
    for block in &doc.blocks {
        match block {
            DiffBlock::Rows(rows) => {
                entries.extend(rows.iter().map(VisibleEntry::Line));
            }
            DiffBlock::Collapsed { id, rows } => {
                if expanded_ids.contains(id) {
                    entries.extend(rows.iter().map(VisibleEntry::Line));
                } else {
                    entries.push(VisibleEntry::Expander {
                        id: *id,
                        count: rows.len(),
                    });
                }
            }
        }
    }
    entries
}

fn collect_split_entries<'a>(
    doc: &'a DiffDocument,
    expanded_ids: &HashSet<usize>,
) -> Vec<SplitEntry<'a>> {
    let mut entries = Vec::new();
    let mut pending_rows: Vec<&'a [DiffRow]> = Vec::new();

    for block in &doc.blocks {
        match block {
            DiffBlock::Rows(rows) => pending_rows.push(rows),
            DiffBlock::Collapsed { id, rows } => {
                if expanded_ids.contains(id) {
                    pending_rows.push(rows);
                } else {
                    flush_split_slices(&mut pending_rows, &mut entries);
                    entries.push(SplitEntry::Expander {
                        id: *id,
                        count: rows.len(),
                    });
                }
            }
        }
    }
    flush_split_slices(&mut pending_rows, &mut entries);
    entries
}

fn flush_split_slices<'a>(pending: &mut Vec<&'a [DiffRow]>, out: &mut Vec<SplitEntry<'a>>) {
    for slice in pending.drain(..) {
        for pair in pair_rows_for_split(slice) {
            out.push(SplitEntry::Pair {
                left: pair.left,
                right: pair.right,
            });
        }
    }
}

/// Renders unified diff gutter + horizontally scrollable (or narrow-wrapped) code pane.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_unified_view(
    id: &ElementId,
    doc: &DiffDocument,
    expanded_ids: &HashSet<usize>,
    x_scroll: ScrollHandle,
    state: Entity<DiffViewState>,
    ln_col_w: Pixels,
    find: Option<&FindHighlight>,
    narrow_wrap: bool,
    cx: &App,
) -> AnyElement {
    let entries = collect_unified_entries(doc, expanded_ids);
    let mut match_cursor = 0usize;

    if narrow_wrap {
        let theme = cx.theme();
        let rows: Vec<AnyElement> = entries
            .iter()
            .enumerate()
            .map(|(ix, entry)| match entry {
                VisibleEntry::Line(row) => {
                    render_wrapped_unified_row(row, ln_col_w, find, &mut match_cursor, cx)
                }
                VisibleEntry::Expander {
                    id: collapse_id,
                    count,
                } => render_expander_strip(
                    (id.clone(), format!("u-exp-n-{ix}")).into(),
                    *collapse_id,
                    *count,
                    true,
                    state.clone(),
                    cx,
                ),
            })
            .collect();
        return div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .pb(px(4.0))
            .bg(theme.bg_side)
            .children(rows)
            .into_any_element();
    }

    let mut gutter_rows = Vec::with_capacity(entries.len());
    let mut code_rows = Vec::with_capacity(entries.len());

    for (ix, entry) in entries.iter().enumerate() {
        match entry {
            VisibleEntry::Line(row) => {
                gutter_rows.push(render_gutter_row(
                    row.kind,
                    &[row.old_line, row.new_line],
                    ln_col_w,
                    px(16.0),
                    cx,
                ));
                code_rows.push(render_code_line(row, find, &mut match_cursor, cx));
            }
            VisibleEntry::Expander {
                id: collapse_id,
                count,
            } => {
                gutter_rows.push(render_expander_strip(
                    (id.clone(), format!("u-exp-g-{ix}")).into(),
                    *collapse_id,
                    *count,
                    false,
                    state.clone(),
                    cx,
                ));
                code_rows.push(render_expander_strip(
                    (id.clone(), format!("u-exp-c-{ix}")).into(),
                    *collapse_id,
                    *count,
                    true,
                    state.clone(),
                    cx,
                ));
            }
        }
    }

    render_gutter_and_code_pane(id, "u", gutter_rows, code_rows, x_scroll, cx)
}

struct SplitSide<'a> {
    tag: &'static str,
    is_left: bool,
    x_scroll: ScrollHandle,
    entries: &'a [SplitEntry<'a>],
}

fn render_split_side(
    id: &ElementId,
    side: SplitSide<'_>,
    state: Entity<DiffViewState>,
    ln_col_w: Pixels,
    find: Option<&FindHighlight>,
    match_cursor: &mut usize,
    cx: &App,
) -> AnyElement {
    let SplitSide {
        tag: side_tag,
        is_left,
        x_scroll,
        entries,
    } = side;
    let theme = cx.theme();
    let row_h = cx.theme().components.diff.row_height;
    let hatch_bg = pattern_slash(theme.hatch, 1.5, 5.5);

    let mut gutter_rows = Vec::with_capacity(entries.len());
    let mut code_rows = Vec::with_capacity(entries.len());

    for (ix, entry) in entries.iter().enumerate() {
        match entry {
            SplitEntry::Pair { left, right } => {
                let maybe_row = if is_left { *left } else { *right };
                if let Some(row) = maybe_row {
                    let ln = if is_left { row.old_line } else { row.new_line };
                    gutter_rows.push(render_gutter_row(row.kind, &[ln], ln_col_w, px(14.0), cx));
                    code_rows.push(render_code_line(row, find, match_cursor, cx));
                } else {
                    gutter_rows.push(
                        div()
                            .h(row_h)
                            .w(ln_col_w + px(14.0))
                            .bg(hatch_bg)
                            .into_any_element(),
                    );
                    code_rows.push(div().w_full().h(row_h).bg(hatch_bg).into_any_element());
                }
            }
            SplitEntry::Expander {
                id: collapse_id,
                count,
            } => {
                gutter_rows.push(render_expander_strip(
                    (id.clone(), format!("{side_tag}-exp-g-{ix}")).into(),
                    *collapse_id,
                    *count,
                    false,
                    state.clone(),
                    cx,
                ));
                code_rows.push(render_expander_strip(
                    (id.clone(), format!("{side_tag}-exp-c-{ix}")).into(),
                    *collapse_id,
                    *count,
                    true,
                    state.clone(),
                    cx,
                ));
            }
        }
    }

    let pane = render_gutter_and_code_pane(id, side_tag, gutter_rows, code_rows, x_scroll, cx);
    div()
        .flex()
        .flex_row()
        .flex_1()
        .min_w_0()
        .when(is_left, |this| {
            this.border_r(theme.borders.thin).border_color(theme.line)
        })
        .child(pane)
        .into_any_element()
}

pub(crate) struct SplitViewScroll {
    pub(crate) left: ScrollHandle,
    pub(crate) right: ScrollHandle,
}

/// Renders left/right split columns with independent horizontal scrolling.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_split_view(
    id: &ElementId,
    doc: &DiffDocument,
    expanded_ids: &HashSet<usize>,
    x_scroll: SplitViewScroll,
    state: Entity<DiffViewState>,
    ln_col_w: Pixels,
    find: Option<&FindHighlight>,
    cx: &App,
) -> AnyElement {
    let entries = collect_split_entries(doc, expanded_ids);
    let mut match_cursor = 0usize;
    let left_col = render_split_side(
        id,
        SplitSide {
            tag: "left",
            is_left: true,
            x_scroll: x_scroll.left,
            entries: &entries,
        },
        state.clone(),
        ln_col_w,
        find,
        &mut match_cursor,
        cx,
    );
    let right_col = render_split_side(
        id,
        SplitSide {
            tag: "right",
            is_left: false,
            x_scroll: x_scroll.right,
            entries: &entries,
        },
        state,
        ln_col_w,
        find,
        &mut match_cursor,
        cx,
    );

    div()
        .flex()
        .flex_row()
        .w_full()
        .child(left_col)
        .child(right_col)
        .into_any_element()
}
