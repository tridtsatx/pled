//! The tool card: a rounded frame, the title in its top edge, one band per
//! outcome on every row, nothing under ANSI-16 or mono but the frame.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use pled_harness_render::{ColorMode, RenderOptions, Theme, display_width};
use pled_harness_types::transcript::ToolStatus;

use super::{card, card_body_width, paint_block, status_bg};
use crate::ui::toolcell::{ToolCallView, render};

fn truecolor(width: u16) -> RenderOptions {
    RenderOptions::with_theme_color(width, false, Theme::truecolor(), ColorMode::Truecolor)
}

fn ansi(width: u16) -> RenderOptions {
    RenderOptions::with_theme_color(width, false, Theme::ansi(), ColorMode::Ansi)
}

fn call(status: ToolStatus) -> ToolCallView<'static> {
    ToolCallView {
        name: "bash",
        title: "bash cargo test",
        status,
        preview: "running 3 tests\ntest a ... ok\n[exit code 0]",
        diff: None,
        duration_ms: Some(1200),
        streamed: None,
    }
}

fn width_of(line: &Line<'_>) -> usize {
    line.spans.iter().map(|s| display_width(&s.content)).sum()
}

fn text(line: &Line<'_>) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

const STATUSES: [ToolStatus; 5] = [
    ToolStatus::Running,
    ToolStatus::Ok,
    ToolStatus::Error,
    ToolStatus::Denied,
    ToolStatus::Backgrounded,
];

#[test]
fn each_outcome_has_its_band() {
    let opts = truecolor(60);
    let theme = &opts.theme;
    assert_eq!(status_bg(ToolStatus::Running, &opts), theme.tool_pending_bg);
    assert_eq!(status_bg(ToolStatus::Ok, &opts), theme.tool_success_bg);
    assert_eq!(status_bg(ToolStatus::Error, &opts), theme.tool_error_bg);
    assert_eq!(status_bg(ToolStatus::Denied, &opts), theme.tool_error_bg);
    assert_eq!(
        status_bg(ToolStatus::Backgrounded, &opts),
        theme.tool_success_bg
    );
    // The three bands are three different colours.
    assert!(theme.tool_pending_bg.bg.is_some());
    assert_ne!(theme.tool_pending_bg, theme.tool_success_bg);
    assert_ne!(theme.tool_success_bg, theme.tool_error_bg);
}

/// `mockMain` row 17: `╭─ ✔ bash  <args> ─── … ─ 0.2s ─╮`, the card one
/// column short of the dialog, its body between `│ ` and ` │`.
#[test]
fn the_card_frames_the_body_with_the_title_in_its_top_edge() {
    let opts = truecolor(40);
    let title = vec![Span::raw("✔ bash"), Span::raw("  rg x")];
    let meta = vec![Span::raw("0.2s")];
    let body = vec![Line::from("hit")];
    let lines = card(title, meta, body, opts.theme.tool_success_bg, 40, &opts);
    let rows: Vec<String> = lines.iter().map(text).collect();
    assert_eq!(
        rows[0],
        format!("╭─ ✔ bash  rg x {} 0.2s ─╮", "─".repeat(15))
    );
    assert_eq!(rows[1], format!("│ hit{}│", " ".repeat(33)));
    assert_eq!(rows[2], format!("╰{}╯", "─".repeat(37)));
    assert!(lines.iter().all(|l| width_of(l) == 39));
    assert_eq!(card_body_width(40), 35);
}

/// The title is cut before the meta, and the meta only goes when no title
/// would be left beside it.
#[test]
fn a_narrow_card_cuts_the_title_and_keeps_the_meta() {
    let opts = truecolor(24);
    let title = vec![Span::raw("✔ read  a/very/long/path/to/a/file.rs")];
    let lines = card(
        title,
        vec![Span::raw("40ms")],
        Vec::new(),
        Style::default(),
        24,
        &opts,
    );
    let top = text(&lines[0]);
    assert_eq!(display_width(&top), 23, "{top}");
    assert!(top.ends_with(" 40ms ─╮"), "{top}");
    assert!(top.contains('…'), "{top}");
}

#[test]
fn every_row_of_a_tool_card_sits_on_its_band() {
    let opts = truecolor(60);
    for status in STATUSES {
        for expanded in [false, true] {
            let lines = render(&call(status), 60, &opts, 0, expanded);
            let band = status_bg(status, &opts).bg;
            let (gap, block) = lines.split_last().expect("a block and its gap");
            assert!(block.len() >= 2, "{status:?}: top and bottom edge");
            for row in block {
                assert_eq!(width_of(row), 59, "{status:?}: the card's width");
                for span in &row.spans {
                    assert_eq!(span.style.bg, band, "{status:?}: {:?}", span.content);
                }
            }
            assert_eq!(*gap, Line::default(), "the gap between cells stays bare");
        }
    }
}

/// A diff row carries its own band across the card's padding.
#[test]
fn a_row_with_its_own_band_keeps_it_to_the_frame() {
    let opts = truecolor(30);
    let own = opts.theme.diff_added_bg;
    let body = vec![Line::from(Span::styled("+x", opts.theme.green.patch(own)))];
    let lines = card(
        Vec::new(),
        Vec::new(),
        body,
        opts.theme.tool_success_bg,
        30,
        &opts,
    );
    let row = &lines[1];
    assert_eq!(
        row.spans[0].style.bg, opts.theme.tool_success_bg.bg,
        "the edge"
    );
    for span in &row.spans[1..row.spans.len() - 1] {
        assert_eq!(span.style.bg, own.bg, "{:?}", span.content);
    }
}

#[test]
fn ansi_and_mono_draw_the_frame_without_a_band() {
    for opts in [
        ansi(60),
        RenderOptions::with_theme_color(60, false, Theme::truecolor(), ColorMode::Mono),
    ] {
        for status in STATUSES {
            let lines = render(&call(status), 60, &opts, 0, false);
            assert!(text(&lines[0]).starts_with("╭─ "), "{status:?}");
            for row in &lines {
                for span in &row.spans {
                    assert_eq!(span.style.bg, None, "{status:?}: {:?}", span.content);
                }
            }
        }
    }
}

#[test]
fn an_ascii_card_uses_plus_minus_and_bars() {
    let opts = RenderOptions::with_theme_color(20, true, Theme::ansi(), ColorMode::Ansi);
    let lines = card(
        vec![Span::raw("+ bash")],
        Vec::new(),
        vec![Line::from("x")],
        Style::default(),
        20,
        &opts,
    );
    assert!(text(&lines[0]).starts_with("+- + bash -"));
    assert!(text(&lines[1]).starts_with("| x"));
    assert!(text(&lines[2]).starts_with("+---"));
}

#[test]
fn painting_patches_only_spans_without_a_background() {
    let opts = truecolor(20);
    let own = Style::default().bg(ratatui::style::Color::Rgb(1, 2, 3));
    let mut lines = vec![Line::from(vec![
        Span::styled("ab", own),
        Span::styled("cd", opts.theme.dim),
    ])];
    let band = opts.theme.tool_error_bg;
    paint_block(&mut lines, band, 20);
    assert_eq!(lines[0].spans[0].style, own);
    assert_eq!(lines[0].spans[1].style, opts.theme.dim.patch(band));
    assert_eq!(width_of(&lines[0]), 20);
    assert_eq!(lines[0].spans[2].style.bg, band.bg);

    // An empty band is a no-op.
    let before = lines.clone();
    paint_block(&mut lines, Style::default(), 40);
    assert_eq!(lines, before);
}
