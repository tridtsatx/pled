//! A `CellKind::WarnBlock` (mockup `mockMain` rows 29–30):
//!
//! ```text
//! ⚠ daemon was running an older build · restarted it, session reattached
//!  │ 0.4.1 → 0.5.0 · protocol 13 → 14
//! ```
//!
//! The first line is the head: a yellow `⚠`, the part before the first ` · ` in
//! bold, the rest in the plain text colour. Every further line hangs on a faint
//! ` │ ` gutter in dim. Ordinary warning notices keep their plain look (`cells`).

use ratatui::text::{Line, Span};

use pled_harness_render::{RenderOptions, display_width, truncate_to_width, wrap_text};

#[cfg(test)]
#[path = "warn_notice_tests.rs"]
mod warn_notice_tests;

const HEAD_SEP: &str = " · ";

pub(crate) fn render(text: &str, width: u16, opts: &RenderOptions) -> Vec<Line<'static>> {
    let width = width as usize;
    let mut lines = text.lines();
    let head = lines.next().unwrap_or_default();
    let (title, detail) = match head.split_once(HEAD_SEP) {
        Some((title, detail)) => (title, Some(detail)),
        None => (head, None),
    };

    let sign = if opts.glyphs.ascii { "! " } else { "⚠ " };
    let mut room = width.saturating_sub(display_width(sign));
    let title = truncate_to_width(title, room, true);
    room = room.saturating_sub(display_width(&title));
    let mut spans = vec![
        Span::styled(sign, opts.theme.yellow),
        Span::styled(title, opts.theme.bold),
    ];
    if let Some(detail) = detail
        && room > display_width(HEAD_SEP)
    {
        let detail = format!("{HEAD_SEP}{detail}");
        spans.push(Span::styled(
            truncate_to_width(&detail, room, true),
            opts.theme.fg,
        ));
    }
    let mut out = vec![Line::from(spans)];

    let gutter = format!(" {} ", opts.glyphs.vline);
    let body_w = width.saturating_sub(display_width(&gutter)).max(1);
    for line in lines {
        for part in wrap_text(line, body_w) {
            out.push(Line::from(vec![
                Span::styled(gutter.clone(), opts.theme.faint),
                Span::styled(part, opts.theme.dim),
            ]));
        }
    }
    out.push(Line::default());
    out
}
