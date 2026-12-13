//! Header cell rendered at the top of the transcript (`mockMain` row 0): one
//! row naming the app, the project, its branch and the session —
//!
//! ```text
//!  pled  ~/Documents/zed/codeapp  dev  ·  session 3f2a
//! ```
//!
//! — then a blank row. An empty transcript gets the welcome banner instead:
//! the mascot with the same row beside it, the byline under it and the
//! phrase of the day on the right.

use ratatui::text::{Line, Span};

use pled_harness_i18n::t;
use pled_harness_render::RenderOptions;

use crate::state::transcript::HeaderInfo;
pub use crate::state::transcript::HeaderPlace;
use crate::ui::{mascot, phrases};

#[cfg(test)]
#[path = "header_tests.rs"]
mod header_tests;

/// Gap between the mascot and the title.
const GAP: usize = 3;

/// Minimum gap between the title block and the right-aligned phrase of the day;
/// below it the phrase is dropped rather than crowding the title.
const PHRASE_GAP: usize = 4;

/// Welcome cascade stagger: one mascot row arrives per this many milliseconds,
/// then the title, then the byline.
const CASCADE_ROW_MS: u64 = 40;

/// Render the non-persisted header transcript cell. `welcome` (an empty
/// transcript) draws the banner; otherwise the header is its single row.
/// Below width 40 the banner drops the mascot.
///
/// `welcome_ms` is the age of the session UI. Inside the welcome window the
/// banner cascades in: mascot rows top-down, one per `CASCADE_ROW_MS`, then the
/// title, then the byline. Rows that have not arrived yet are blank
/// placeholders, so the banner's height — and the transcript's scroll — never
/// shifts while the cascade plays. Past the window this is the same static
/// banner as before.
pub fn render(
    info: &HeaderInfo,
    width: u16,
    opts: &RenderOptions,
    frame: u64,
    welcome_ms: u64,
    welcome: bool,
) -> Vec<Line<'static>> {
    let title = title_spans(info, opts);
    if !welcome {
        let mut row = vec![Span::raw(" ")];
        row.extend(title);
        let row = pled_harness_render::truncate_spans(&row, width as usize, opts.glyphs.ellipsis);
        return vec![Line::from(row), Line::default()];
    }
    let byline = format!(
        "{}{}v{}",
        t!("tui-header-byline"),
        opts.glyphs.dot_sep,
        info.version
    );
    let title_w: usize = title
        .iter()
        .map(|s| pled_harness_render::display_width(&s.content))
        .sum();

    let stage = if welcome_ms < crate::state::WELCOME_ANIM_MS {
        welcome_ms / CASCADE_ROW_MS
    } else {
        u64::MAX
    };

    if width < 40 {
        let mut row = vec![Span::raw(" ")];
        row.extend(title.clone());
        return vec![
            if stage > 0 {
                Line::from(pled_harness_render::truncate_spans(
                    &row,
                    width as usize,
                    opts.glyphs.ellipsis,
                ))
            } else {
                Line::default()
            },
            if stage > 1 {
                Line::from(Span::styled(format!(" {byline}"), opts.theme.faint))
            } else {
                Line::default()
            },
            Line::default(),
        ];
    }

    let mascot_lines = if opts.glyphs.ascii {
        mascot::render_ascii_frame(frame, info.truecolor)
    } else {
        mascot::render_frame(info.mascot, frame, info.truecolor)
    };

    // Vertically centre the single title line against the mascot block.
    let title_row = mascot_lines.len().saturating_sub(1) / 2;
    let mascot_width = if opts.glyphs.ascii {
        mascot_lines.iter().map(line_width).max().unwrap_or(0)
    } else {
        mascot::WIDTH
    };

    let phrase = phrases::translated_phrase_of_the_day(info.day);
    let title_end = mascot_width + GAP + title_w;
    let phrase_w = pled_harness_render::display_width(&phrase);
    // Right-aligned on the title row, only when it fits without crowding the title.
    let phrase_pad = (width as usize)
        .checked_sub(title_end + PHRASE_GAP + phrase_w)
        .map(|slack| slack + PHRASE_GAP);
    // The title keeps to the row: a long path is cut, never wrapped.
    let title_room = (width as usize).saturating_sub(mascot_width + GAP);
    let title = pled_harness_render::truncate_spans(&title, title_room, opts.glyphs.ellipsis);

    let mascot_rows = mascot_lines.len();
    // The title arrives once every mascot row has landed; the byline one step later.
    let title_due = stage > mascot_rows as u64;
    let byline_due = stage > mascot_rows as u64 + 1;
    let mut lines = Vec::with_capacity(mascot_rows + 2);
    for (row, mascot_line) in mascot_lines.into_iter().enumerate() {
        if row as u64 >= stage {
            lines.push(Line::default());
            continue;
        }
        let drawn = line_width(&mascot_line);
        let mut spans = mascot_line.spans;
        if row == title_row && title_due {
            let pad = mascot_width.saturating_sub(drawn) + GAP;
            spans.push(Span::raw(" ".repeat(pad)));
            spans.extend(title.iter().cloned());
            if let Some(pad) = phrase_pad {
                spans.push(Span::raw(" ".repeat(pad)));
                spans.push(Span::styled(phrase.clone(), opts.theme.faint));
            }
        } else if row == title_row + 1 && byline_due {
            let pad = mascot_width.saturating_sub(drawn) + GAP;
            spans.push(Span::raw(" ".repeat(pad)));
            spans.push(Span::styled(byline.clone(), opts.theme.faint));
        }
        lines.push(Line::from(spans));
    }
    // A mascot too short to hold the byline row still gets the byline, under the block.
    if title_row + 1 >= mascot_rows {
        lines.push(if byline_due {
            Line::from(vec![
                Span::raw(" ".repeat(mascot_width + GAP)),
                Span::styled(byline, opts.theme.faint),
            ])
        } else {
            Line::default()
        });
    }
    lines.push(Line::default());

    lines
}

/// `pled` accent bold, the project dim, the branch green, the session
/// faint — each left out when unknown.
fn title_spans(info: &HeaderInfo, opts: &RenderOptions) -> Vec<Span<'static>> {
    let place = &info.place;
    let mut spans = vec![Span::styled(
        "pled",
        opts.theme
            .accent
            .add_modifier(ratatui::style::Modifier::BOLD),
    )];
    if !place.cwd.is_empty() {
        spans.push(Span::styled(format!("  {}", place.cwd), opts.theme.dim));
    }
    if let Some(branch) = place.branch.as_deref().filter(|b| !b.is_empty()) {
        spans.push(Span::styled(format!("  {branch}"), opts.theme.green));
    }
    if !place.session.is_empty() {
        spans.push(Span::styled(
            format!("  {}  session {}", dot(opts), place.session),
            opts.theme.faint,
        ));
    }
    spans
}

/// The bare middle dot of `dot_sep` (`·`, `.` under ASCII).
fn dot(opts: &RenderOptions) -> &'static str {
    opts.glyphs.dot_sep.trim()
}

fn line_width(line: &Line<'_>) -> usize {
    line.spans
        .iter()
        .map(|s| pled_harness_render::display_width(&s.content))
        .sum()
}
