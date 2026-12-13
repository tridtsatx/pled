//! The tool card (`mockMain` rows 17-27): a rounded frame in the `border`
//! colour with the title set into its top edge and the meta flush right,
//!
//! ```text
//! ╭─ ✔ bash  rg -n SURFACE_MIX crates/ ──────────────── 0.2s ─╮
//! │ crates/pled-harness-render/src/theme_derive.rs:66: const …      │
//! ╰───────────────────────────────────────────────────────────╯
//! ```
//!
//! the whole card on one band whose tint says how the call went. The card
//! leaves one column free at the dialog's right edge; the blank row that
//! separates cells stays unpainted. A body row whose content brings its own
//! band (a diff row) carries that band across the card's inner padding too.

use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

use pled_harness_render::{RenderOptions, display_width, truncate_spans};
use pled_harness_types::transcript::ToolStatus;

use crate::ui::chrome::border_set;

#[cfg(test)]
#[path = "toolcell_bg_tests.rs"]
mod toolcell_bg_tests;

/// Columns a card leaves free at the dialog's right edge (`mockMain`: an
/// 86-wide card in the 87-wide dialog).
const CARD_MARGIN: usize = 1;
/// `│ ` before a body row's content and ` │` after it.
const CARD_INSET: usize = 2;
/// Below this card width there is no room for a frame: the rows go bare.
const MIN_CARD_W: usize = 8;

/// Band for a call's outcome. Running is pending; a failure or a refusal is
/// an error. A call cancelled or interrupted mid-turn arrives as `Error`
/// (the wire has no separate status for it), so it reads as one too. A call
/// moved to the background did what it was asked — start the job — and the
/// job's own result cell later carries its outcome.
pub(crate) fn status_bg(status: ToolStatus, opts: &RenderOptions) -> Style {
    match status {
        ToolStatus::Running => opts.theme.tool_pending_bg,
        ToolStatus::Ok | ToolStatus::Backgrounded => opts.theme.tool_success_bg,
        ToolStatus::Error | ToolStatus::Denied => opts.theme.tool_error_bg,
    }
}

fn card_width(width: usize) -> usize {
    width.saturating_sub(CARD_MARGIN)
}

/// Columns a body row's content may take in a card drawn `width` wide.
pub(crate) fn card_body_width(width: usize) -> usize {
    let card = card_width(width);
    if card < MIN_CARD_W {
        width
    } else {
        card - 2 * CARD_INSET
    }
}

/// The card: `title` set into the top edge, `meta` flush right in it, the
/// `body` rows framed, all of it on `bg`. The title is the elastic part —
/// cut from its end, so a call's argument yields before its name — and the
/// meta goes only when not even a cell of title would be left beside it.
pub(crate) fn card(
    title: Vec<Span<'static>>,
    meta: Vec<Span<'static>>,
    body: Vec<Line<'static>>,
    bg: Style,
    width: usize,
    opts: &RenderOptions,
) -> Vec<Line<'static>> {
    let cw = card_width(width);
    if cw < MIN_CARD_W {
        let mut out = vec![Line::from(truncate_spans(
            &title,
            width,
            opts.glyphs.ellipsis,
        ))];
        out.extend(body);
        return out;
    }
    let set = border_set(opts);
    let border = opts.theme.border.patch(bg);
    let h = set.horizontal_top;
    let width_of =
        |spans: &[Span<'_>]| -> usize { spans.iter().map(|s| display_width(&s.content)).sum() };

    // `╭─ ` + title + ` ` + fill + (` ` + meta + ` ─╮` | `╮`).
    let mut meta = meta;
    let mut fixed = 6;
    if !meta.is_empty() {
        fixed = 9 + width_of(&meta);
        if fixed >= cw {
            meta.clear();
            fixed = 6;
        }
    }
    let title = truncate_spans(&title, cw - fixed, opts.glyphs.ellipsis);
    let fill = cw - fixed + 1 - width_of(&title);
    let mut top = vec![Span::styled(format!("{}{h} ", set.top_left), border)];
    top.extend(on_bg(title, bg));
    top.push(Span::styled(format!(" {}", h.repeat(fill)), border));
    if meta.is_empty() {
        top.push(Span::styled(set.top_right, border));
    } else {
        top.push(Span::styled(" ", border));
        top.extend(on_bg(meta, bg));
        top.push(Span::styled(format!(" {h}{}", set.top_right), border));
    }

    let inner = cw - 2 * CARD_INSET;
    let mut out = Vec::with_capacity(body.len() + 2);
    out.push(Line::from(top));
    for row in body {
        let content = truncate_spans(&row.spans, inner, opts.glyphs.ellipsis);
        // A row with a band of its own (a diff row) keeps it to the frame.
        let row_bg = content
            .iter()
            .find_map(|s| s.style.bg.filter(|c| *c != Color::Reset))
            .map_or(bg, |c| Style::default().bg(c));
        let used = width_of(&content);
        let mut spans = vec![
            Span::styled(set.vertical_left, border),
            Span::styled(" ", row_bg),
        ];
        spans.extend(on_bg(content, row_bg));
        spans.push(Span::styled(" ".repeat(inner - used + 1), row_bg));
        spans.push(Span::styled(set.vertical_right, border));
        out.push(Line::from(spans));
    }
    out.push(Line::from(Span::styled(
        format!(
            "{}{}{}",
            set.bottom_left,
            set.horizontal_bottom.repeat(cw - 2),
            set.bottom_right
        ),
        border,
    )));
    out
}

/// `spans` on `bg` where they bring no background of their own.
fn on_bg(spans: Vec<Span<'static>>, bg: Style) -> impl Iterator<Item = Span<'static>> {
    spans.into_iter().map(move |mut span| {
        if matches!(span.style.bg, None | Some(Color::Reset)) {
            span.style = span.style.patch(bg);
        }
        span
    })
}

/// Paint `bg` across every row of a block: a span without a background of
/// its own takes the band (a badge or a diff band keeps its own), and each
/// row is padded to `width` so the band runs edge to edge. An empty `bg`
/// (ANSI-16, mono) leaves the rows exactly as they were.
pub(crate) fn paint_block(lines: &mut [Line<'static>], bg: Style, width: usize) {
    let Some(color) = bg.bg else {
        return;
    };
    for line in lines {
        for span in &mut line.spans {
            if matches!(span.style.bg, None | Some(Color::Reset)) {
                span.style.bg = Some(color);
            }
        }
        let used: usize = line.spans.iter().map(|s| display_width(&s.content)).sum();
        if used < width {
            line.spans.push(Span::styled(
                " ".repeat(width - used),
                Style::default().bg(color),
            ));
        }
    }
}
