//! The diff inside a tool card (`mockMain`'s edit card): `<n> │ <sign><code>`
//! rows, the number column at least three wide, the text in the row's colour
//! — green added, red removed, dim context — over the row's band. The file
//! headers are left out (the card's title names the file), so is the first
//! hunk header; every later one becomes a `…` row, and the jump in the line
//! numbers says the rest.

use ratatui::text::{Line, Span};

use super::{Row, RowKind, band_style, fold_context, folded_text, num_width, parse_rows};
use crate::RenderOptions;
use crate::wrap::{display_width, truncate_to_width};

/// Narrowest number column, so the `│` of a short file's card lines up with
/// a longer one's.
const MIN_NUM_W: usize = 3;

/// A unified diff as card rows, `opts.width` wide. `expanded` keeps every
/// context line instead of the `… N lines` marker, as `render_diff_ex` does.
pub fn render_diff_card(diff: &str, opts: &RenderOptions, expanded: bool) -> Vec<Line<'static>> {
    let rows = parse_rows(diff, false);
    let nw = num_width(&rows).max(MIN_NUM_W);
    let rows = if expanded { rows } else { fold_context(rows) };
    // The number column left blank, so a marker row keeps the rule.
    let rule = format!("{:nw$} {} ", "", opts.glyphs.vline);
    let marker = |text: String| {
        Line::from(vec![
            Span::styled(rule.clone(), opts.theme.faint),
            Span::styled(text, opts.theme.faint),
        ])
    };

    let mut out = Vec::with_capacity(rows.len());
    let mut hunks = 0usize;
    for row in &rows {
        match row.kind {
            RowKind::Header => {}
            RowKind::Hunk => {
                hunks += 1;
                if hunks > 1 {
                    out.push(marker(opts.glyphs.ellipsis.to_string()));
                }
            }
            RowKind::Meta => out.push(marker(row.text.clone())),
            RowKind::Fold(n) => out.push(marker(folded_text(n, opts))),
            RowKind::Add | RowKind::Del | RowKind::Ctx => out.push(code_row(row, nw, opts)),
        }
    }
    out
}

/// `  23 │ -    surface: …` — number and rule faint, sign and code in the
/// row's colour, the band (truecolor only) across the whole width.
fn code_row(row: &Row, nw: usize, opts: &RenderOptions) -> Line<'static> {
    let (sign, style) = match row.kind {
        RowKind::Add => ("+", opts.theme.green),
        RowKind::Del => ("-", opts.theme.red),
        RowKind::Ctx | RowKind::Header | RowKind::Hunk | RowKind::Meta | RowKind::Fold(_) => {
            (" ", opts.theme.dim)
        }
    };
    let width = opts.width as usize;
    let head = format!("{:>nw$} {} ", row.num, opts.glyphs.vline);
    let code_w = width.saturating_sub(display_width(&head) + 1);
    let code = truncate_to_width(&row.text, code_w, true);
    let mut spans = vec![
        Span::styled(head, opts.theme.faint),
        Span::styled(format!("{sign}{code}"), style),
    ];
    if let Some(band) = band_style(opts, row.kind) {
        for s in &mut spans {
            s.style = band.patch(s.style);
        }
        let used: usize = spans.iter().map(|s| display_width(&s.content)).sum();
        if used < width {
            spans.push(Span::styled(" ".repeat(width - used), band));
        }
    }
    Line::from(spans)
}
