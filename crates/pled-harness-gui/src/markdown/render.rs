//! Renderer from `pled_harness_render::markdown_ir::Block` to GPUI elements matching the
//! Graphite mockup (`pled-mockup/src/ui/markdown.jsx` and `transcript.css`).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ElementId, FontStyle, FontWeight, HighlightStyle, InteractiveText, Pixels,
    ScrollHandle, SharedString, StrikethroughStyle, StyledText, TextAlign, UnderlineStyle, Window,
    div, px,
};
use pled_harness_i18n::t;
use pled_harness_render::markdown_ir::{Block, InlineRun, TableAlignment};

use crate::theme::Theme;
use crate::widgets::CodeBlock;
use crate::widgets::activity::pulse;
use crate::widgets::code_block::{
    FindHighlight, MAX_FIND_MATCHES, active_match_probe, find_match_ranges, merge_find_highlights,
};

use super::layout::{
    FrameBlockLayouts, SelectableCodeBlockConfig, SelectableCodeBlockElement, SelectableTextConfig,
    SelectableTextElement,
};
use super::model::{MarkdownDocument, PreparedBlock, PreparedLink, SelectableLeaf};
use super::path_links::{PathLinks, add_text_links};
use super::selection::Selection;

/// Callback invoked when a link inside markdown text is clicked.
pub(crate) type LinkClickCallback = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// Pre-computed highlight runs, monospace font overrides, and link targets for a sequence
/// of [`InlineRun`]s.
#[derive(Clone, Debug, PartialEq)]
pub struct InlineStyleData {
    pub text: SharedString,
    pub highlights: Vec<(Range<usize>, HighlightStyle)>,
    pub font_family_overrides: Vec<(Range<usize>, SharedString)>,
    pub code_ranges: Vec<Range<usize>>,
    pub links: Vec<PreparedLink>,
}

/// Converts [`InlineRun`]s into sorted, non-overlapping `StyledText` highlight ranges,
/// `with_font_family_overrides` monospace ranges for inline code, and clickable links.
///
/// Every inline-code byte range also produces a matching highlight range so GPUI's
/// `StyledText::apply_font_family_overrides` always receives exact `TextRun` boundaries
/// and switches those spans to the theme's monospace family.
pub fn build_inline_styles(runs: &[InlineRun], theme: &Theme) -> InlineStyleData {
    let mut text = String::new();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let mut font_family_overrides: Vec<(Range<usize>, SharedString)> = Vec::new();
    let mut code_ranges: Vec<Range<usize>> = Vec::new();
    let mut links: Vec<PreparedLink> = Vec::new();
    let mono_family = theme.fonts.mono.clone();

    for run in runs {
        if run.text.is_empty() {
            continue;
        }
        let start = text.len();
        text.push_str(&run.text);
        let end = text.len();
        let range = start..end;

        if run.code {
            code_ranges.push(range.clone());
            font_family_overrides.push((range.clone(), mono_family.clone()));
        }

        if let Some(url) = &run.link {
            if let Some(prev) = links.last_mut()
                && prev.url.as_ref() == url.as_str()
                && prev.range.end == start
            {
                prev.range.end = end;
            } else {
                links.push(PreparedLink {
                    range: range.clone(),
                    url: SharedString::from(url),
                });
            }
        }

        if let Some(style) = highlight_style_for_run(run, theme) {
            highlights.push((range, style));
        }
    }

    InlineStyleData {
        text: SharedString::from(text),
        highlights,
        font_family_overrides,
        code_ranges,
        links,
    }
}

fn highlight_style_for_run(run: &InlineRun, theme: &Theme) -> Option<HighlightStyle> {
    if !run.bold && !run.italic && !run.strikethrough && !run.code && run.link.is_none() {
        return None;
    }

    let color = if run.code {
        Some(theme.fg_strong)
    } else if run.link.is_some() {
        Some(theme.accent_text)
    } else if run.bold {
        Some(theme.fg_strong)
    } else {
        None
    };

    let font_weight = run.bold.then_some(FontWeight::SEMIBOLD);
    let font_style = run.italic.then_some(FontStyle::Italic);
    let underline = run.link.as_ref().map(|_| UnderlineStyle {
        thickness: px(1.0),
        color: Some(theme.accent_text.opacity(0.45)),
        wavy: false,
    });
    let strikethrough = run.strikethrough.then_some(StrikethroughStyle {
        thickness: px(1.0),
        color: Some(theme.fg_dim),
    });

    // Inline code backgrounds are painted as rounded quads in `SelectableTextElement`
    // beneath selection highlights so selected code stays crisp without obscured glyphs.
    Some(HighlightStyle {
        color,
        font_weight,
        font_style,
        background_color: None,
        underline,
        strikethrough,
        fade_out: None,
    })
}

/// Shared rendering state threaded through recursive IR block rendering.
pub(crate) struct RenderContext<'a> {
    pub(crate) base_id: ElementId,
    pub(crate) theme: &'a Theme,
    pub(crate) selection: Selection,
    pub(crate) frame_layouts: Rc<RefCell<FrameBlockLayouts>>,
    pub(crate) code_x_scrolls: Rc<RefCell<HashMap<usize, ScrollHandle>>>,
    pub(crate) last_down_was_left: Rc<Cell<bool>>,
    pub(crate) has_selection_now: Rc<dyn Fn(&App) -> bool>,
    pub(crate) on_link_click: Option<LinkClickCallback>,
    /// Paths, `pled://` links and bare URLs in the text become links too (assistant answers).
    pub(crate) path_links: Option<Rc<PathLinks>>,
    pub(crate) find_highlight: Option<&'a FindHighlight>,
    pub(crate) find_cursor: Option<Rc<Cell<usize>>>,
}

fn apply_find_to_text(
    text: &str,
    base: Vec<(Range<usize>, HighlightStyle)>,
    ctx: &RenderContext<'_>,
) -> (Vec<(Range<usize>, HighlightStyle)>, Option<AnyElement>) {
    let (Some(hl), Some(cursor)) = (ctx.find_highlight, ctx.find_cursor.as_ref()) else {
        return (base, None);
    };
    let (matches, _) = find_match_ranges(text, hl.query.as_ref(), MAX_FIND_MATCHES);
    if matches.is_empty() {
        return (base, None);
    }
    let start_ord = cursor.get();
    cursor.set(start_ord + matches.len());
    let active_local = hl.active_ordinal.and_then(|ord| {
        (ord >= start_ord && ord < start_ord + matches.len()).then(|| ord - start_ord)
    });
    let probe = active_local
        .and_then(|_| hl.active_bounds.clone())
        .map(active_match_probe);
    (
        merge_find_highlights(base, &matches, active_local, ctx.theme),
        probe,
    )
}

fn wrap_with_probe(el: SelectableTextElement, probe: Option<AnyElement>) -> AnyElement {
    match probe {
        Some(probe) => div()
            .relative()
            .min_w_0()
            .child(el)
            .child(probe)
            .into_any_element(),
        None => el.into_any_element(),
    }
}

fn code_x_scroll(ctx: &RenderContext<'_>, leaf_ix: usize) -> ScrollHandle {
    ctx.code_x_scrolls
        .borrow_mut()
        .entry(leaf_ix)
        .or_default()
        .clone()
}

/// Renders all prepared blocks of `doc` into GPUI elements in document order.
pub(crate) fn render_document(
    doc: &MarkdownDocument,
    streaming: bool,
    ctx: &RenderContext<'_>,
) -> Vec<AnyElement> {
    if let Some(code_opts) = doc.code_options() {
        let Some(leaf) = doc.leaf(0) else {
            return Vec::new();
        };
        let x_scroll = code_x_scroll(ctx, leaf.index);
        let mut widget = CodeBlock::new((ctx.base_id.clone(), "code-doc"), leaf.plain_text.clone())
            .show_header(false)
            .show_copy_button(false)
            .show_line_numbers(code_opts.show_line_numbers)
            .start_line(code_opts.start_line)
            .x_scroll_handle(x_scroll.clone())
            .find_highlight(ctx.find_highlight.cloned());
        if let Some(hint) = &code_opts.lang_hint {
            widget = widget.lang_hint(hint.clone());
        }
        let sel_range = ctx.selection.block_range(leaf.index, leaf.text_len());
        let wrapped = SelectableCodeBlockElement::new(SelectableCodeBlockConfig {
            inner: widget.into_any_element(),
            block_ix: leaf.index,
            has_header: false,
            show_line_numbers: code_opts.show_line_numbers,
            start_line: code_opts.start_line,
            text: leaf.plain_text.clone(),
            selection_range: sel_range,
            selection_overlay: ctx.theme.accent.opacity(0.18),
            x_scroll,
            frame_layouts: ctx.frame_layouts.clone(),
        });
        return vec![div().w_full().min_w_0().child(wrapped).into_any_element()];
    }

    let total = doc.block_count();
    let mut elements = Vec::with_capacity(total + usize::from(streaming));

    for (block_ix, prepared) in doc.blocks().enumerate() {
        let is_first = block_ix == 0;
        let is_last = block_ix + 1 == total;
        let mut leaf_cursor = 0usize;
        let elem = render_block(
            &prepared.ir,
            prepared,
            &mut leaf_cursor,
            0,
            is_first,
            is_last,
            ctx,
        );
        elements.push(elem);
    }

    // The caller sets `streaming` only while the turn is live, so the pulse stops with it.
    if streaming && !doc.ends_with_unclosed_code_block() {
        let caret = div()
            .w(px(7.0))
            .h(px(14.0))
            .mt(ctx.theme.spacing.s2)
            .bg(ctx.theme.accent)
            .rounded(ctx.theme.radii.xs);
        elements.push(pulse(caret, (ctx.base_id.clone(), "caret")).into_any_element());
    }

    elements
}

fn render_block(
    block: &Block,
    prepared: &PreparedBlock,
    leaf_cursor: &mut usize,
    list_depth: usize,
    is_first: bool,
    is_last: bool,
    ctx: &RenderContext<'_>,
) -> AnyElement {
    match block {
        Block::Paragraph(_) => render_paragraph(prepared, leaf_cursor, is_last, ctx),
        Block::Heading { level, .. } => {
            render_heading(*level, prepared, leaf_cursor, is_first, is_last, ctx)
        }
        Block::Code {
            language,
            lang,
            text,
            closed,
        } => render_code_block(
            CodeRenderSpec {
                language: language.as_deref(),
                lang: *lang,
                text,
                closed: *closed,
            },
            prepared,
            leaf_cursor,
            is_last,
            ctx,
        ),
        Block::List {
            ordered,
            start,
            items,
        } => render_list(
            ListRenderSpec {
                ordered: *ordered,
                start: *start,
                items,
                depth: list_depth,
            },
            prepared,
            leaf_cursor,
            is_last,
            ctx,
        ),
        Block::BlockQuote(children) => {
            render_blockquote(children, prepared, leaf_cursor, list_depth, is_last, ctx)
        }
        Block::ThematicBreak => div()
            .w_full()
            .h(ctx.theme.borders.thin)
            .my(ctx.theme.spacing.s12)
            .bg(ctx.theme.line)
            .into_any_element(),
        Block::Table {
            alignments,
            header,
            rows,
        } => render_table(
            alignments,
            header,
            rows,
            prepared,
            leaf_cursor,
            is_last,
            ctx,
        ),
    }
}

fn next_leaf<'a>(
    prepared: &'a PreparedBlock,
    leaf_cursor: &mut usize,
) -> Option<&'a SelectableLeaf> {
    let leaf = prepared.leaves.get(*leaf_cursor)?;
    *leaf_cursor += 1;
    Some(leaf)
}

fn render_paragraph(
    prepared: &PreparedBlock,
    leaf_cursor: &mut usize,
    is_last: bool,
    ctx: &RenderContext<'_>,
) -> AnyElement {
    let Some(leaf) = next_leaf(prepared, leaf_cursor) else {
        return div().into_any_element();
    };
    let text_el = build_selectable_inline_element(leaf, TextAlign::Left, true, ctx);
    div()
        .w_full()
        .min_w_0()
        .when(!is_last, |this| this.mb(ctx.theme.spacing.s8))
        .child(text_el)
        .into_any_element()
}

fn render_heading(
    level: u8,
    prepared: &PreparedBlock,
    leaf_cursor: &mut usize,
    is_first: bool,
    is_last: bool,
    ctx: &RenderContext<'_>,
) -> AnyElement {
    let Some(leaf) = next_leaf(prepared, leaf_cursor) else {
        return div().into_any_element();
    };
    let theme = ctx.theme;
    let (font_size, line_h, color) = heading_metrics(level, theme);
    let text_el = build_selectable_inline_element(leaf, TextAlign::Left, true, ctx);

    div()
        .w_full()
        .min_w_0()
        .when(!is_first, |this| this.mt(theme.spacing.s16))
        .when(!is_last, |this| this.mb(theme.spacing.s6))
        .text_size(font_size)
        .line_height(line_h)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .child(text_el)
        .into_any_element()
}

fn heading_metrics(level: u8, theme: &Theme) -> (Pixels, Pixels, gpui::Hsla) {
    match level {
        1 => (theme.font_sizes.fs_20, px(28.0), theme.fg_strong),
        2 => (theme.font_sizes.fs_16, px(24.0), theme.fg_strong),
        3 | 4 => (theme.font_sizes.fs_14, px(22.0), theme.fg_strong),
        5 => (theme.font_sizes.fs_13, px(20.0), theme.fg_strong),
        _ => (theme.font_sizes.fs_13, px(20.0), theme.fg_dim),
    }
}

struct CodeRenderSpec<'a> {
    language: Option<&'a str>,
    lang: Option<pled_harness_render::syntax::Lang>,
    text: &'a str,
    closed: bool,
}

fn render_code_block(
    spec: CodeRenderSpec<'_>,
    prepared: &PreparedBlock,
    leaf_cursor: &mut usize,
    is_last: bool,
    ctx: &RenderContext<'_>,
) -> AnyElement {
    let Some(leaf) = next_leaf(prepared, leaf_cursor) else {
        return div().into_any_element();
    };

    let leaf_ix = leaf.index;
    let code_id = (ctx.base_id.clone(), format!("md-code-{leaf_ix}"));
    let x_scroll = code_x_scroll(ctx, leaf_ix);
    let local_find = ctx.find_highlight.and_then(|hl| {
        let cursor = ctx.find_cursor.as_ref()?;
        let count = spec
            .text
            .split('\n')
            .map(|l| {
                find_match_ranges(l, hl.query.as_ref(), MAX_FIND_MATCHES)
                    .0
                    .len()
            })
            .sum::<usize>();
        let start_ord = cursor.get();
        cursor.set(start_ord + count);
        let active_ordinal = hl
            .active_ordinal
            .and_then(|ord| (ord >= start_ord && ord < start_ord + count).then(|| ord - start_ord));
        Some(FindHighlight {
            query: hl.query.clone(),
            active_ordinal,
            active_bounds: active_ordinal.and_then(|_| hl.active_bounds.clone()),
        })
    });
    let mut widget = CodeBlock::new(code_id, spec.text.to_owned())
        .show_line_numbers(false)
        .x_scroll_handle(x_scroll.clone())
        .find_highlight(local_find);
    if let Some(detected) = spec.lang {
        widget = widget.lang(detected);
    }
    if let Some(hint) = spec.language {
        widget = widget.lang_hint(hint.to_owned());
    }

    let has_header = if spec.closed {
        if spec.lang.is_none() && spec.language.is_none() {
            widget = widget.title(t!("transcript-code-plain-text"));
        }
        widget = widget.show_header(true).show_copy_button(true);
        true
    } else {
        // Streaming open fence: omit closing copy chrome; keep language tag only if known.
        let show_head = spec.language.is_some() || spec.lang.is_some();
        widget = widget.show_header(show_head).show_copy_button(false);
        show_head
    };

    let sel_range = ctx.selection.block_range(leaf.index, leaf.text_len());
    let overlay_color = ctx.theme.accent.opacity(0.18);
    let wrapped = SelectableCodeBlockElement::new(SelectableCodeBlockConfig {
        inner: widget.into_any_element(),
        block_ix: leaf.index,
        has_header,
        show_line_numbers: false,
        start_line: 1,
        text: leaf.plain_text.clone(),
        selection_range: sel_range,
        selection_overlay: overlay_color,
        x_scroll,
        frame_layouts: ctx.frame_layouts.clone(),
    });

    div()
        .w_full()
        .min_w_0()
        .mt(ctx.theme.spacing.s8)
        .when(!is_last, |this| this.mb(ctx.theme.spacing.s12))
        .child(wrapped)
        .into_any_element()
}

struct ListRenderSpec<'a> {
    ordered: bool,
    start: u64,
    items: &'a [pled_harness_render::markdown_ir::ListItem],
    depth: usize,
}

fn render_list(
    spec: ListRenderSpec<'_>,
    prepared: &PreparedBlock,
    leaf_cursor: &mut usize,
    is_last: bool,
    ctx: &RenderContext<'_>,
) -> AnyElement {
    let theme = ctx.theme;
    let mut rows = Vec::with_capacity(spec.items.len());

    for (offset, item) in spec.items.iter().enumerate() {
        let marker = if spec.ordered {
            let num = spec.start.saturating_add(offset as u64);
            div()
                .flex()
                .flex_shrink_0()
                .justify_end()
                .min_w(px(20.0))
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_12)
                .line_height(px(23.0))
                .text_color(theme.fg_dim)
                .child(format!("{num}."))
        } else {
            let glyph = match spec.depth {
                0 => "•",
                1 => "◦",
                _ => "▪",
            };
            div()
                .flex()
                .flex_shrink_0()
                .justify_center()
                .w(px(14.0))
                .line_height(px(23.0))
                .text_color(theme.fg_dim)
                .child(glyph)
        };

        let child_count = item.blocks.len();
        let mut children = Vec::with_capacity(child_count);
        for (ix, child_block) in item.blocks.iter().enumerate() {
            children.push(render_block(
                child_block,
                prepared,
                leaf_cursor,
                spec.depth + 1,
                ix == 0,
                ix + 1 == child_count,
                ctx,
            ));
        }

        rows.push(
            div()
                .flex()
                .flex_row()
                .items_start()
                .w_full()
                .min_w_0()
                .gap(theme.spacing.s8)
                .child(marker)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .children(children),
                ),
        );
    }

    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(theme.spacing.s2)
        .when(spec.depth > 0, |this| this.mt(theme.spacing.s2))
        .when(spec.depth == 0 && !is_last, |this| {
            this.mb(theme.spacing.s8)
        })
        .children(rows)
        .into_any_element()
}

fn render_blockquote(
    children: &[Block],
    prepared: &PreparedBlock,
    leaf_cursor: &mut usize,
    list_depth: usize,
    is_last: bool,
    ctx: &RenderContext<'_>,
) -> AnyElement {
    let theme = ctx.theme;
    let child_count = children.len();
    let mut rendered = Vec::with_capacity(child_count);
    for (ix, child) in children.iter().enumerate() {
        rendered.push(render_block(
            child,
            prepared,
            leaf_cursor,
            list_depth,
            ix == 0,
            ix + 1 == child_count,
            ctx,
        ));
    }

    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .pl(theme.spacing.s12)
        .py(theme.spacing.s2)
        .border_l(ctx.theme.borders.thick)
        .border_color(theme.line_strong)
        .text_color(theme.fg_dim)
        .when(!is_last, |this| this.mb(theme.spacing.s8))
        .children(rendered)
        .into_any_element()
}

fn render_table(
    alignments: &[TableAlignment],
    header: &[String],
    rows: &[Vec<String>],
    prepared: &PreparedBlock,
    leaf_cursor: &mut usize,
    is_last: bool,
    ctx: &RenderContext<'_>,
) -> AnyElement {
    let col_count = header
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0))
        .max(alignments.len());
    if col_count == 0 {
        return div().into_any_element();
    }

    let theme = ctx.theme;
    let first_leaf = prepared.first_leaf;
    let table_id = (ctx.base_id.clone(), format!("md-table-{first_leaf}"));
    let mut cells: Vec<AnyElement> =
        Vec::with_capacity((usize::from(!header.is_empty()) + rows.len()) * col_count);

    if !header.is_empty() {
        for col in 0..col_count {
            let align = alignments.get(col).copied().unwrap_or(TableAlignment::None);
            let leaf = (col < header.len())
                .then(|| next_leaf(prepared, leaf_cursor))
                .flatten();
            cells.push(render_table_cell(leaf, col, true, align, ctx));
        }
    }

    for row in rows {
        for col in 0..col_count {
            let align = alignments.get(col).copied().unwrap_or(TableAlignment::None);
            let leaf = (col < row.len())
                .then(|| next_leaf(prepared, leaf_cursor))
                .flatten();
            cells.push(render_table_cell(leaf, col, false, align, ctx));
        }
    }

    let cols = u16::try_from(col_count).unwrap_or(u16::MAX);
    let x_scroll = code_x_scroll(ctx, first_leaf);
    div()
        .relative()
        .w_full()
        .min_w_0()
        .mt(theme.spacing.s8)
        .when(!is_last, |this| this.mb(theme.spacing.s12))
        .child(
            div()
                .id(table_id.clone())
                .flex()
                .flex_row()
                .w_full()
                .min_w_0()
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(&x_scroll)
                .on_scroll(crate::widgets::scrollbar::contain_scroll_x(
                    x_scroll.clone(),
                ))
                .child(
                    div()
                        .grid()
                        .grid_cols_max_content(cols)
                        .flex_shrink_0()
                        .min_w_full()
                        .pb(px(8.0))
                        .text_size(theme.font_sizes.fs_13)
                        .line_height(px(20.0))
                        .children(cells),
                ),
        )
        .child(crate::widgets::Scrollbar::horizontal(
            (ctx.base_id.clone(), format!("md-table-bar-{first_leaf}")),
            x_scroll,
        ))
        .into_any_element()
}

fn render_table_cell(
    leaf: Option<&SelectableLeaf>,
    col: usize,
    is_header: bool,
    align: TableAlignment,
    ctx: &RenderContext<'_>,
) -> AnyElement {
    let theme = ctx.theme;
    let text_align = table_alignment_to_text_align(align);
    let cell_body = leaf.map(|leaf| build_selectable_plain_element(leaf, text_align, false, ctx));

    let mut cell = div()
        .flex()
        .flex_col()
        .justify_center()
        .min_w(px(84.0))
        .min_h(px(26.0))
        .py(theme.spacing.s4)
        .pr(theme.spacing.s16)
        .when(col > 0, |this| this.pl(theme.spacing.s4))
        .border_b(ctx.theme.borders.thin)
        .border_color(if is_header {
            theme.line_strong
        } else {
            theme.line
        })
        .text_align(text_align);

    cell = match align {
        TableAlignment::None | TableAlignment::Left => cell.items_start(),
        TableAlignment::Center => cell.items_center(),
        TableAlignment::Right => cell.items_end(),
    };

    if is_header {
        cell = cell
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.fg_dim)
            .whitespace_nowrap();
    } else if col == 0 {
        // Matches mockup `.md td:first-child` monospace column styling.
        cell = cell
            .font_family(theme.fonts.mono.clone())
            .text_size(theme.font_sizes.code)
            .text_color(theme.fg);
    } else {
        cell = cell.text_color(theme.fg);
    }

    cell.children(cell_body).into_any_element()
}

fn table_alignment_to_text_align(align: TableAlignment) -> TextAlign {
    match align {
        TableAlignment::None | TableAlignment::Left => TextAlign::Left,
        TableAlignment::Center => TextAlign::Center,
        TableAlignment::Right => TextAlign::Right,
    }
}

fn styles_for_leaf(leaf: &SelectableLeaf, theme: &Theme) -> InlineStyleData {
    if leaf.runs.is_empty() {
        return InlineStyleData {
            text: leaf.plain_text.clone(),
            highlights: Vec::new(),
            font_family_overrides: Vec::new(),
            code_ranges: Vec::new(),
            links: Vec::new(),
        };
    }
    build_inline_styles(&leaf.runs, theme)
}

fn build_selectable_inline_element(
    leaf: &SelectableLeaf,
    text_align: TextAlign,
    stretch_width: bool,
    ctx: &RenderContext<'_>,
) -> AnyElement {
    let mut styled_data = styles_for_leaf(leaf, ctx.theme);
    if let Some(paths) = &ctx.path_links {
        styled_data = add_text_links(styled_data, paths, ctx.theme);
    }
    let (highlights, probe) =
        apply_find_to_text(styled_data.text.as_ref(), styled_data.highlights, ctx);
    let mut styled = StyledText::new(styled_data.text);
    if !highlights.is_empty() {
        styled = styled.with_highlights(highlights);
    }
    if !styled_data.font_family_overrides.is_empty() {
        styled = styled.with_font_family_overrides(styled_data.font_family_overrides);
    }
    let layout = styled.layout().clone();

    let inner: AnyElement = if styled_data.links.is_empty() {
        styled.into_any_element()
    } else {
        let ranges: Vec<Range<usize>> = styled_data
            .links
            .iter()
            .map(|link| link.range.clone())
            .collect();
        let urls: Vec<SharedString> = styled_data
            .links
            .iter()
            .map(|link| link.url.clone())
            .collect();
        let last_left = ctx.last_down_was_left.clone();
        let has_sel = ctx.has_selection_now.clone();
        let custom_cb = ctx.on_link_click.clone();
        let leaf_ix = leaf.index;
        let text_id = (ctx.base_id.clone(), format!("md-text-{leaf_ix}"));

        InteractiveText::new(text_id, styled)
            .on_click(ranges, move |range_ix, window, cx| {
                if !last_left.get() || has_sel(cx) {
                    return;
                }
                if let Some(url) = urls.get(range_ix) {
                    if let Some(cb) = &custom_cb {
                        cb(url.as_ref(), window, cx);
                    } else {
                        cx.open_url(url.as_ref());
                    }
                }
            })
            .into_any_element()
    };

    let sel_range = ctx.selection.block_range(leaf.index, leaf.text_len());
    wrap_with_probe(
        SelectableTextElement::new(SelectableTextConfig {
            inner,
            layout,
            block_ix: leaf.index,
            text_len: leaf.text_len(),
            text_align,
            stretch_width,
            code_ranges: styled_data.code_ranges,
            selection_range: sel_range,
            code_chip_bg: ctx.theme.surface_2,
            code_chip_radius: ctx.theme.radii.xs,
            selection_bg: ctx.theme.sel,
            frame_layouts: ctx.frame_layouts.clone(),
        }),
        probe,
    )
}

fn build_selectable_plain_element(
    leaf: &SelectableLeaf,
    text_align: TextAlign,
    stretch_width: bool,
    ctx: &RenderContext<'_>,
) -> AnyElement {
    let (highlights, probe) = apply_find_to_text(leaf.plain_text.as_ref(), Vec::new(), ctx);
    let mut styled = StyledText::new(leaf.plain_text.clone());
    if !highlights.is_empty() {
        styled = styled.with_highlights(highlights);
    }
    let layout = styled.layout().clone();
    let sel_range = ctx.selection.block_range(leaf.index, leaf.text_len());
    wrap_with_probe(
        SelectableTextElement::new(SelectableTextConfig {
            inner: styled.into_any_element(),
            layout,
            block_ix: leaf.index,
            text_len: leaf.text_len(),
            text_align,
            stretch_width,
            code_ranges: Vec::new(),
            selection_range: sel_range,
            code_chip_bg: ctx.theme.surface_2,
            code_chip_radius: ctx.theme.radii.xs,
            selection_bg: ctx.theme.sel,
            frame_layouts: ctx.frame_layouts.clone(),
        }),
        probe,
    )
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod render_tests;
