use pled_harness_render::{ColorMode, Theme};

use crate::state::transcript::CellKind;

use super::*;

fn opts(width: u16) -> RenderOptions {
    RenderOptions::with_theme_color(width, false, Theme::truecolor(), ColorMode::Truecolor)
}

fn text(line: &Line<'_>) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

fn width_of(line: &Line<'_>) -> usize {
    line.spans.iter().map(|s| display_width(&s.content)).sum()
}

fn bash(command: &str, output: &str, exit_code: Option<i32>, truncated: bool) -> TranscriptKind {
    TranscriptKind::BashCommand {
        command: command.into(),
        output: output.into(),
        exit_code,
        truncated,
    }
}

fn render(kind: &TranscriptKind, opts: &RenderOptions, expanded: bool) -> Vec<Line<'static>> {
    render_item_inner(kind, None, None, None, opts, 0, expanded)
}

/// `mockThink`: fourteen-odd lines of reasoning, the mockup's opening six.
fn reasoning(lines: usize) -> TranscriptKind {
    let mock = [
        "The olive tint has to come from SURFACE_MIX: it blends",
        "selected_bg towards faint, and both are green-tinted in",
        "pled-dark, so every mix stays olive. A neutral palette",
        "needs its own surface value instead of a derived one.",
        "Checking palettes.rs for overrides first, then the",
        "derive table.",
    ];
    let text = (0..lines)
        .map(|i| {
            mock.get(i)
                .map_or_else(|| format!("line {i}"), |l| l.to_string())
        })
        .collect::<Vec<_>>()
        .join("\n");
    TranscriptKind::Reasoning {
        text,
        complete: true,
    }
}

/// `ui.show_thinking = false` (the default): reasoning draws nothing at all.
#[test]
fn hidden_thinking_draws_no_reasoning() {
    let opts = opts(60);
    assert!(!opts.thinking);
    assert!(render(&reasoning(20), &opts, false).is_empty());
    assert!(render(&reasoning(20), &opts, true).is_empty());
}

/// `mockThink` right half: the thinking line as the head, the text dim italic
/// indented 2, folded to six rows with `… +N lines · ctrl+o`.
#[test]
fn shown_thinking_is_the_mockup_block_folded_to_six_lines() {
    let opts = opts(60).thinking(true);
    let kind = reasoning(20);
    let lines = render_item_inner(&kind, None, Some("14s".into()), None, &opts, 0, false);
    let rows: Vec<String> = lines.iter().map(text).collect();
    let dump = rows.join("\n");
    let tokens = pled_harness_types::time::format_tokens(u64::from(
        pled_harness_types::message::estimate_tokens(match &kind {
            TranscriptKind::Reasoning { text, .. } => text,
            _ => unreachable!(),
        }),
    ));
    assert_eq!(
        rows[0],
        format!("✻ Thinking… (14s · ↓ {tokens} tokens)"),
        "{dump}"
    );
    assert_eq!(
        rows[1],
        "  The olive tint has to come from SURFACE_MIX: it blends"
    );
    assert_eq!(rows[6], "  derive table.");
    assert_eq!(rows[7], "  … +14 lines · ctrl+o", "{dump}");
    assert_eq!(rows[8], "");
    assert_eq!(rows.len(), 9);
    assert_eq!(lines[0].spans[0].style, opts.theme.accent);
    assert_eq!(lines[0].spans[1].style, opts.theme.fg);
    assert_eq!(lines[0].spans[2].style, opts.theme.dim);
    let body = lines[1].spans[1].style;
    assert_eq!(body.fg, opts.theme.dim.fg);
    assert!(body.add_modifier.contains(Modifier::ITALIC));
    assert_eq!(lines[7].spans[1].style, opts.theme.faint);

    // Expanded (ctrl+o, a click): every line, no fold row.
    let open = render_item_inner(&kind, None, Some("14s".into()), None, &opts, 0, true);
    assert_eq!(open.len(), 1 + 20 + 1);
    assert!(!open.iter().map(text).any(|r| r.contains("+14 lines")));

    // Short reasoning needs no fold; a span not known yet shows only tokens.
    let short = render_item_inner(&reasoning(3), None, None, None, &opts, 0, false);
    assert_eq!(short.len(), 1 + 3 + 1);
    assert!(
        text(&short[0]).starts_with("✻ Thinking… (↓ "),
        "{}",
        text(&short[0])
    );

    // Live, the activity line is the head: the block shows only its text,
    // and nothing at all before any text arrived.
    let live = TranscriptKind::Reasoning {
        text: "weighing it".into(),
        complete: false,
    };
    let rows: Vec<String> = render(&live, &opts, false).iter().map(text).collect();
    assert_eq!(rows, ["  weighing it", ""]);
    let empty = TranscriptKind::Reasoning {
        text: String::new(),
        complete: false,
    };
    assert!(render(&empty, &opts, false).is_empty());

    // A copy drops the indent, as it drops the answer's marker.
    let cell = CellKind::Item(kind);
    assert_eq!(decoration_width(&cell, &lines[1], &opts), 2);
    assert_eq!(decoration_width(&cell, &lines[0], &opts), 0);
}

/// `mockMain` rows 2-13: the band on `surface` across the dialog, the bar
/// in `user_bar` on every row, the text from column 2 in the `bold` colour
/// but not its weight.
#[test]
fn the_user_message_is_a_full_width_band_with_a_bar_and_bold_coloured_text() {
    let opts = opts(30);
    let lines = render(
        &TranscriptKind::User {
            text: "make me a weather bot that also tells jokes".into(),
        },
        &opts,
        false,
    );
    // A padding row, two wrapped rows, a padding row, the blank separator.
    assert_eq!(lines.len(), 5);
    for row in &lines[..4] {
        assert!(text(row).starts_with("▌ "));
        assert_eq!(width_of(row), 30, "the band spans the whole row");
        for span in &row.spans {
            assert_eq!(span.style.bg, opts.theme.surface.bg);
        }
        assert_eq!(row.spans[0].style.fg, opts.theme.user_bar.fg);
    }
    assert!(text(&lines[1]).starts_with("▌ make me"));
    let words = &lines[1].spans[1];
    assert_eq!(words.style.fg, opts.theme.bold.fg);
    let bold = ratatui::style::Modifier::BOLD;
    assert!(
        !words.style.add_modifier.contains(bold),
        "the colour, not the weight"
    );
    for pad in [&lines[0], &lines[3]] {
        assert_eq!(
            text(pad).trim_end(),
            "▌",
            "a padding row is the bar on an empty band"
        );
    }
    assert_eq!(
        lines[4],
        Line::default(),
        "the separator is not part of the band"
    );
}

#[test]
fn the_user_band_padding_rows_copy_as_blank_lines() {
    let opts = opts(30);
    let kind = TranscriptKind::User { text: "hi".into() };
    let lines = render(&kind, &opts, false);
    let cell = CellKind::Item(kind.clone());
    for row in &lines[..3] {
        let lead = decoration_width(&cell, row, &opts);
        assert_eq!(lead, 2, "the bar is decoration on every band row");
    }
    let copied: Vec<String> = lines[..3]
        .iter()
        .map(|row| {
            let t = text(row);
            t.chars().skip(2).collect::<String>().trim_end().to_string()
        })
        .collect();
    assert_eq!(copied, ["", "hi", ""]);
}

#[test]
fn the_user_band_falls_back_to_an_ascii_bar() {
    let opts = RenderOptions::with_theme_color(20, true, Theme::ansi(), ColorMode::Ansi);
    let lines = render(&TranscriptKind::User { text: "hi".into() }, &opts, false);
    assert!(text(&lines[0]).starts_with("| "));
    assert!(text(&lines[1]).starts_with("| hi"));
    // ANSI-16 has no band background: the bar and the weight carry it.
    for row in &lines {
        assert!(row.spans.iter().all(|s| s.style.bg.is_none()));
    }
    let bold = ratatui::style::Modifier::BOLD;
    assert!(lines[1].spans[1].style.add_modifier.contains(bold));
}

/// A band row is what other rows join the band with (an image chip below the
/// text): the content behind the bar, padded on the band to the full width.
#[test]
fn a_band_row_frames_any_content_it_is_given() {
    let opts = opts(20);
    let line = band_row(
        vec![Span::styled(
            " chip ",
            opts.theme.cyan.patch(opts.theme.selected_bg),
        )],
        &opts,
    );
    assert_eq!(text(&line).trim_end(), "▌  chip");
    // A span with its own background keeps it; the rest of the row is band.
    assert_eq!(line.spans[1].style.bg, opts.theme.selected_bg.bg);
    assert_eq!(line.spans[2].style.bg, opts.theme.surface.bg);
    assert_eq!(width_of(&line), 20);
}

#[test]
fn the_answer_carries_a_marker_and_a_hanging_indent() {
    let opts = opts(24);
    let lines = render(
        &TranscriptKind::Assistant {
            text: "Sure, I will scaffold a command line tool first.".into(),
            complete: true,
        },
        &opts,
        false,
    );
    assert!(text(&lines[0]).starts_with("● Sure"));
    let body: Vec<&Line<'_>> = lines.iter().filter(|l| !l.spans.is_empty()).collect();
    assert!(body.len() > 1, "the answer wraps at this width");
    for row in &body[1..] {
        assert!(
            text(row).starts_with("  "),
            "continuation rows hang under the text"
        );
    }
    for row in &lines {
        assert!(
            width_of(row) <= 24,
            "the indent never pushes a row past the edge"
        );
    }
}

#[test]
fn a_live_tail_takes_the_marker_only_when_nothing_above_has_it() {
    let opts = opts(40);
    let first = assistant_markdown("hello", &opts, true);
    let tail = assistant_markdown("world", &opts, false);
    assert!(text(&first[0]).starts_with("● "));
    assert!(text(&tail[0]).starts_with("  world"));
}

/// B24: a long `!cmd` header used to run off the unwrapped paragraph.
#[test]
fn a_long_bang_command_is_cut_to_the_header_width() {
    let opts = opts(40);
    let command = format!("echo {}", "x".repeat(200));
    let lines = render(&bash(&command, "ok", Some(0), false), &opts, false);
    for row in &lines {
        assert!(width_of(row) <= 40, "row too wide: {:?}", text(row));
    }
    assert!(text(&lines[0]).contains("bash"));
}

/// B24: a multi-line command used to put raw newlines into one span.
#[test]
fn a_multi_line_bang_command_never_puts_a_newline_in_a_row() {
    let opts = opts(60);
    let lines = render(&bash("echo a\necho b", "a\nb", Some(0), false), &opts, true);
    for row in &lines {
        assert!(!text(row).contains('\n'));
    }
    let all: Vec<String> = lines.iter().map(text).collect();
    assert!(all.iter().any(|l| l.contains("echo a")));
    assert!(
        all.iter().any(|l| l.contains("echo b")),
        "expanded shows the whole command"
    );
}

/// B24: every output line used to render, with no fold and no ctrl+o.
#[test]
fn bang_command_output_folds_and_expands_like_a_tool_call() {
    let opts = opts(60);
    let output: Vec<String> = (0..40).map(|i| format!("line {i}")).collect();
    let kind = bash("seq 40", &output.join("\n"), Some(0), false);
    let folded = render(&kind, &opts, false);
    let expanded = render(&kind, &opts, true);
    let folded_text: Vec<String> = folded.iter().map(text).collect();
    assert!(folded_text.iter().any(|l| l.contains("more lines")));
    assert!(!folded_text.iter().any(|l| l.contains("line 20")));
    let expanded_text: Vec<String> = expanded.iter().map(text).collect();
    assert!(expanded_text.iter().any(|l| l.contains("line 20")));
    assert!(expanded.len() > folded.len());
}

/// B24: the `truncated` flag used to be ignored.
#[test]
fn a_capped_bang_command_says_its_output_was_cut() {
    let opts = opts(60);
    let lines = render(&bash("yes", "y\ny", Some(0), true), &opts, false);
    assert!(lines.iter().any(|l| text(l).contains("output truncated")));
    let lines = render(&bash("yes", "y\ny", Some(0), false), &opts, false);
    assert!(!lines.iter().any(|l| text(l).contains("output truncated")));
}

#[test]
fn a_failed_bang_command_gets_a_failed_glyph_and_its_exit_code() {
    let opts = opts(60);
    let lines = render(&bash("false", "", Some(1), false), &opts, false);
    let head = text(&lines[0]);
    assert!(
        head.starts_with(&format!("╭─ {} bash  false ", opts.glyphs.fail)),
        "{head}"
    );
    assert_eq!(
        lines[0].spans[1].style.fg, opts.theme.red.fg,
        "the glyph is red"
    );
    assert!(lines.iter().any(|l| text(l).contains("Exited with code 1")));
}

#[test]
fn a_bang_command_sits_on_the_band_of_its_exit_code() {
    let opts = opts(40);
    for (code, band) in [
        (0, opts.theme.tool_success_bg),
        (2, opts.theme.tool_error_bg),
    ] {
        let lines = render(&bash("make", "out", Some(code), false), &opts, false);
        let (gap, block) = lines.split_last().expect("a block and its gap");
        assert_eq!(*gap, Line::default());
        for row in block {
            // The card leaves the dialog's last column free.
            assert_eq!(width_of(row), 39);
            assert_eq!(row.spans.last().and_then(|s| s.style.bg), band.bg);
        }
    }
}

#[test]
fn a_finished_background_job_is_tinted_by_its_outcome() {
    use crate::state::{BackgroundKind, BackgroundOutcome, BackgroundResult};

    let job = |outcome| BackgroundResult {
        kind: BackgroundKind::Task,
        label: "cargo build".into(),
        outcome,
        exit_code: None,
        duration_ms: 1500,
    };
    let opts = opts(40);
    for (outcome, band) in [
        (BackgroundOutcome::Completed, opts.theme.tool_success_bg),
        (BackgroundOutcome::Failed, opts.theme.tool_error_bg),
        (BackgroundOutcome::Killed, opts.theme.tool_pending_bg),
    ] {
        let lines = render_background_result(&job(outcome), 40, &opts);
        assert_eq!(width_of(&lines[0]), 40);
        for span in &lines[0].spans {
            assert_eq!(span.style.bg, band.bg, "{outcome:?}: {:?}", span.content);
        }
    }
    let ansi = RenderOptions::with_theme_color(40, false, Theme::ansi(), ColorMode::Ansi);
    let lines = render_background_result(&job(BackgroundOutcome::Failed), 40, &ansi);
    assert!(lines[0].spans.iter().all(|s| s.style.bg.is_none()));
}

/// The daemon's plan-reminder line: one faint row and the separator.
#[test]
fn an_info_notice_is_one_faint_line() {
    let opts = opts(60);
    let lines = render(
        &TranscriptKind::Notice {
            level: ToastLevel::Info,
            text: "↻ 2 plan items open — continuing (1/3)".into(),
        },
        &opts,
        false,
    );
    assert_eq!(lines.len(), 2);
    assert_eq!(text(&lines[0]), "↻ 2 plan items open — continuing (1/3)");
    assert!(lines[0].spans.iter().all(|s| s.style == opts.theme.faint));
    assert!(text(&lines[1]).is_empty());
}

/// `mockMain` rows 29-30: the warning glyph yellow, the title bold, the rest
/// of the line in fg, the body on a faint gutter in dim.
#[test]
fn a_warning_notice_is_a_glyph_title_and_gutter_block() {
    let opts = opts(80);
    let lines = render(
        &TranscriptKind::Notice {
            level: ToastLevel::Warn,
            text: "daemon was running an older build · restarted it, session reattached\n\
                   0.4.1 → 0.5.0 · protocol 13 → 14"
                .into(),
        },
        &opts,
        false,
    );
    assert_eq!(
        text(&lines[0]),
        "⚠ daemon was running an older build · restarted it, session reattached"
    );
    assert_eq!(text(&lines[1]), " │ 0.4.1 → 0.5.0 · protocol 13 → 14");
    assert_eq!(lines[0].spans[0].style, opts.theme.yellow);
    assert_eq!(lines[0].spans[1].style, opts.theme.bold);
    assert_eq!(lines[0].spans[2].style, opts.theme.fg);
    assert_eq!(lines[1].spans[0].style, opts.theme.faint);
    assert_eq!(lines[1].spans[1].style, opts.theme.dim);
    let cell = CellKind::Item(TranscriptKind::Notice {
        level: ToastLevel::Warn,
        text: String::new(),
    });
    assert_eq!(decoration_width(&cell, &lines[0], &opts), 2);
    assert_eq!(decoration_width(&cell, &lines[1], &opts), 3);
}

/// A card's decoration is its edges and its top edge's fill: the top edge
/// copies as `<title>  <meta>`, a body row as its text, the bottom edge as
/// nothing.
#[test]
fn a_tool_card_copies_without_its_edges() {
    let opts = opts(40);
    let kind = TranscriptKind::ToolCall {
        call_id: "c1".into(),
        name: "bash".into(),
        title: "bash ls".into(),
        intent: None,
        status: ToolStatus::Ok,
        preview: "a.txt".into(),
        diff: None,
        duration_ms: Some(200),
        task: None,
    };
    let lines = render(&kind, &opts, false);
    let cell = CellKind::Item(kind.clone());
    let copied: Vec<String> = lines
        .iter()
        .map(|row| {
            let chars: Vec<char> = text(row).chars().collect();
            let lead = decoration_width(&cell, row, &opts);
            let trail = trailing_decoration_width(&cell, row, &opts);
            let end = chars.len().saturating_sub(trail);
            let keep = |a: usize, b: usize| chars[a.min(b)..b].iter().collect::<String>();
            let out = match decoration_gap(&cell, row, &opts) {
                Some((g0, g1)) => format!("{}  {}", keep(lead, g0), keep(g1, end)),
                None => keep(lead, end.max(lead)),
            };
            out.trim_end().to_string()
        })
        .collect();
    assert_eq!(copied[0], "✔ bash  ls  0.2s");
    assert_eq!(copied[1], "a.txt");
    assert_eq!(copied[2], "", "the bottom edge copies as nothing");
}
