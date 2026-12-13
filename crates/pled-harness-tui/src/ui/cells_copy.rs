//! What a copy of a cell's rows drops: the decoration this module's cells
//! draw around their text — the user band's bar, the answer's marker, a tool
//! card's edges, a notice's glyph and gutter.

use ratatui::text::Line;

use pled_harness_render::{RenderOptions, display_width};
use pled_harness_types::{ToastLevel, TranscriptKind};

use crate::state::transcript::CellKind;

/// How many leading columns of a rendered row are decoration rather than
/// text — the user band's `▌ `, the answer's `● ` and its hanging indent, a
/// tool card's left edge, a notice's glyph or gutter. A copy drops them.
///
/// Every decoration this module draws is the row's first span, so the check
/// is "is the first span exactly the decoration this kind of cell draws":
/// text that merely starts with spaces or a bar is never mistaken for one.
pub(crate) fn decoration_width(kind: &CellKind, line: &Line<'_>, opts: &RenderOptions) -> usize {
    let Some(first) = line.spans.first() else {
        return 0;
    };
    let lead = first.content.as_ref();
    let gutter = |lead: &str| lead == format!(" {} ", opts.glyphs.vline);
    let decorated = match kind {
        CellKind::Gap | CellKind::BackgroundResult(_) | CellKind::WarnBlock(_) => false,
        CellKind::Item(item) => match item {
            TranscriptKind::User { .. } | TranscriptKind::Images { .. } => {
                lead == format!("{} ", crate::ui::chrome::band_bar(opts))
            }
            TranscriptKind::Assistant { .. } => {
                lead == format!("{} ", opts.glyphs.main_dot)
                    || lead == " ".repeat(super::ASSISTANT_INDENT)
            }
            TranscriptKind::ToolCall { .. } | TranscriptKind::BashCommand { .. } => {
                return card_lead(line, opts);
            }
            TranscriptKind::Notice { level, .. } => match level {
                ToastLevel::Error => gutter(lead) || lead == format!("{} ", opts.glyphs.fail),
                ToastLevel::Warn => gutter(lead) || lead == format!("{} ", opts.glyphs.warn),
                ToastLevel::Success | ToastLevel::Info => false,
            },
            TranscriptKind::Reasoning { .. } => lead == " ".repeat(super::REASONING_INDENT),
            TranscriptKind::Permission(_)
            | TranscriptKind::Question { .. }
            | TranscriptKind::AgentMessage { .. } => false,
        },
    };
    if decorated { display_width(lead) } else { 0 }
}

/// How many trailing columns of a rendered row are decoration: a tool
/// card's right edge. Only the cards draw any.
pub(crate) fn trailing_decoration_width(
    kind: &CellKind,
    line: &Line<'_>,
    opts: &RenderOptions,
) -> usize {
    let is_card = matches!(
        kind,
        CellKind::Item(TranscriptKind::ToolCall { .. } | TranscriptKind::BashCommand { .. })
    );
    let Some(last) = line.spans.last().filter(|_| is_card) else {
        return 0;
    };
    let set = crate::ui::chrome::border_set(opts);
    let edge = last.content.as_ref();
    let top_end = format!(" {}{}", set.horizontal_top, set.top_right);
    if edge == set.vertical_right || edge == set.top_right || edge == top_end {
        display_width(edge)
    } else {
        0
    }
}

/// The columns `[start, end)` of a card's top edge between its title and its
/// meta — the `───` fill and the blank before the meta — which a copy turns
/// into two spaces, so the edge copies as `✔ bash  rg x  0.2s`.
pub(crate) fn decoration_gap(
    kind: &CellKind,
    line: &Line<'_>,
    opts: &RenderOptions,
) -> Option<(usize, usize)> {
    let is_card = matches!(
        kind,
        CellKind::Item(TranscriptKind::ToolCall { .. } | TranscriptKind::BashCommand { .. })
    );
    if !is_card || card_lead(line, opts) != 3 {
        return None;
    }
    let h = crate::ui::chrome::border_set(opts).horizontal_top;
    let is_fill = |s: &str| {
        s.strip_prefix(' ')
            .is_some_and(|rest| !rest.is_empty() && rest.split(h).all(str::is_empty))
    };
    let mut col = 0;
    let mut spans = line.spans.iter().skip(1).peekable();
    col += line.spans.first().map_or(0, |s| display_width(&s.content));
    while let Some(span) = spans.next() {
        let w = display_width(&span.content);
        if is_fill(&span.content) {
            // The single blank that opens the meta goes with the fill.
            let blank = spans.peek().is_some_and(|next| next.content == " ");
            return Some((col, col + w + usize::from(blank)));
        }
        col += w;
    }
    None
}

/// A card row's left edge: `╭─ ` before the title, `│ ` before a body row,
/// the whole bottom edge.
fn card_lead(line: &Line<'_>, opts: &RenderOptions) -> usize {
    let set = crate::ui::chrome::border_set(opts);
    let Some(first) = line.spans.first() else {
        return 0;
    };
    let lead = first.content.as_ref();
    if lead == format!("{}{} ", set.top_left, set.horizontal_top) {
        display_width(lead)
    } else if lead == set.vertical_left {
        // The border and the one-cell padding after it.
        display_width(lead) + 1
    } else if lead.starts_with(set.bottom_left) {
        line.spans.iter().map(|s| display_width(&s.content)).sum()
    } else {
        0
    }
}
