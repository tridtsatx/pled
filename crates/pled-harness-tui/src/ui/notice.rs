//! Warning and error notices in the transcript, as a block (`mockMain` rows
//! 29-30):
//!
//! ```text
//! ⚠ daemon was running an older build · restarted it, session reattached
//!  │ 0.4.1 → 0.5.0 · protocol 13 → 14
//! ```
//!
//! The glyph in the level's colour, the title bold, the rest of the first
//! line in fg, then the detail wrapped on a faint ` │ ` gutter in dim. An
//! error's title classifies the `turn failed: <ProviderError>` prefix
//! (`· auth`, `· http 400`, `· network`, …) so the body keeps just the
//! message; a body that is raw JSON yields its `error.message`/`message`
//! field instead. A warning's title is its first line up to the first ` · `.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use pled_harness_app::error_text::format_turn_error;
use pled_harness_render::{RenderOptions, wrap_line, wrap_text};

#[cfg(test)]
#[path = "notice_tests.rs"]
mod notice_tests;

/// An error notice: `✗` red, the classified title, the message (and any
/// actionable hint) on the gutter.
pub(crate) fn render_error(text: &str, width: u16, opts: &RenderOptions) -> Vec<Line<'static>> {
    let summary = format_turn_error(text, opts.glyphs.dot_sep);
    let body = match &summary.hint {
        Some(hint) if summary.detail.is_empty() => hint.clone(),
        Some(hint) => format!("{}\n{hint}", summary.detail),
        None => summary.detail,
    };
    block(
        (opts.glyphs.fail, opts.theme.red),
        &summary.headline,
        "",
        &body,
        width,
        opts,
    )
}

/// A warning notice: `⚠` yellow, the first line's head bold up to its first
/// ` · `, the rest of that line in fg, the following lines on the gutter.
pub(crate) fn render_warning(text: &str, width: u16, opts: &RenderOptions) -> Vec<Line<'static>> {
    let text = text.trim();
    let (first, body) = text.split_once('\n').unwrap_or((text, ""));
    let sep = opts.glyphs.dot_sep;
    let (title, rest) = match first.find(sep) {
        Some(at) => first.split_at(at),
        None => (first, ""),
    };
    block(
        (opts.glyphs.warn, opts.theme.yellow),
        title,
        rest,
        body.trim(),
        width,
        opts,
    )
}

/// The block both levels share; the head wraps under itself, two cells in.
fn block(
    (glyph, tone): (&str, Style),
    title: &str,
    rest: &str,
    body: &str,
    width: u16,
    opts: &RenderOptions,
) -> Vec<Line<'static>> {
    let width = width as usize;
    let mut head = vec![
        Span::styled(format!("{glyph} "), tone),
        Span::styled(title.to_string(), opts.theme.bold),
    ];
    if !rest.is_empty() {
        head.push(Span::styled(rest.to_string(), opts.theme.fg));
    }
    let mut out = wrap_line(Line::from(head), width.max(1), 2);
    if !body.is_empty() {
        // ` │ ` — the gutter hangs under the glyph.
        let body_w = width.saturating_sub(3).max(1);
        for l in wrap_text(body, body_w) {
            out.push(Line::from(vec![
                Span::styled(format!(" {} ", opts.glyphs.vline), opts.theme.faint),
                Span::styled(l, opts.theme.dim),
            ]));
        }
    }
    out.push(Line::default());
    out
}
