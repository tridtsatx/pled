//! Tool-card tests (`mockMain` rows 17-27). Expected strings are built
//! through `pled_harness_render::text` and the glyph table — no display literals
//! inline beyond the frame itself.

use pled_harness_render::{ColorMode, Theme, display_width};

use super::*;
use crate::ui::chrome::short_duration;

/// Colour pinned: these assertions read styles, and the ambient terminal
/// must not decide them.
fn opts(width: u16) -> RenderOptions {
    RenderOptions::with_theme_color(width, false, Theme::truecolor(), ColorMode::Truecolor)
}

fn ascii_opts(width: u16) -> RenderOptions {
    RenderOptions::with_theme_color(width, true, Theme::ansi(), ColorMode::Ansi)
}

fn call<'a>(
    name: &'a str,
    title: &'a str,
    status: ToolStatus,
    preview: &'a str,
) -> ToolCallView<'a> {
    ToolCallView {
        name,
        title,
        status,
        preview,
        diff: None,
        duration_ms: None,
        streamed: None,
    }
}

/// A running call with the output it has produced so far.
fn running<'a>(name: &'a str, title: &'a str, streamed: &'a str) -> ToolCallView<'a> {
    ToolCallView {
        name,
        title,
        status: ToolStatus::Running,
        preview: "",
        diff: None,
        duration_ms: None,
        streamed: Some(crate::state::transcript::ToolStreamView {
            text: streamed,
            dropped: 0,
        }),
    }
}

fn running_capped<'a>(streamed: &'a str, dropped: usize) -> ToolCallView<'a> {
    ToolCallView {
        streamed: Some(crate::state::transcript::ToolStreamView {
            text: streamed,
            dropped,
        }),
        ..running("bash", "bash cargo build", streamed)
    }
}

/// Each row's text, trailing blanks trimmed.
fn text_of(lines: &[Line<'static>]) -> Vec<String> {
    lines
        .iter()
        .map(|l| {
            let row: String = l.spans.iter().map(|s| s.content.as_ref()).collect();
            row.trim_end().to_string()
        })
        .collect()
}

/// `style` on the status band of a call that ended `status`.
fn banded(style: Style, status: ToolStatus, opts: &RenderOptions) -> Style {
    style.patch(status_bg(status, opts))
}

fn lines_preview(n: usize) -> String {
    (0..n)
        .map(|i| format!("output line {i} that is long enough to be cut at a narrow width"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The card's body rows, their `│ ` … `│` edges taken off.
fn body_rows(text: &[String], opts: &RenderOptions) -> Vec<String> {
    let set = crate::ui::chrome::border_set(opts);
    let left = format!("{} ", set.vertical_left);
    text.iter()
        .filter_map(|l| l.strip_prefix(&left))
        .map(|l| {
            l.strip_suffix(set.vertical_right)
                .unwrap_or(l)
                .trim_end()
                .to_string()
        })
        .collect()
}

/// `mockMain` row 17: the glyph in the outcome's colour, the name bold, the
/// argument dim (a bash call's argument is its command), the duration flush
/// right in the top edge.
#[test]
fn the_title_is_glyph_name_and_arg_with_the_meta_flush_right() {
    let opts = opts(80);
    let mut c = call(
        "bash",
        "bash docker ps",
        ToolStatus::Ok,
        "container-a\n[exit code 0]",
    );
    c.duration_ms = Some(400);
    let lines = render(&c, 80, &opts, 0, false);
    let text = text_of(&lines);
    let top = &text[0];
    let ok = opts.glyphs.tool_ok;
    let dur = short_duration(400);
    assert!(
        top.starts_with(&format!("╭─ {ok} bash  docker ps ─")),
        "{top}"
    );
    assert!(top.ends_with(&format!(" {dur} ─╮")), "{top}");
    // The card leaves the dialog's last column free.
    assert_eq!(display_width(top), 79, "{top}");
    let band = |style| banded(style, ToolStatus::Ok, &opts);
    assert_eq!(lines[0].spans[0].style, band(opts.theme.border));
    assert_eq!(lines[0].spans[1].style, band(opts.theme.green));
    assert_eq!(lines[0].spans[2].style, band(opts.theme.bold));
    assert_eq!(lines[0].spans[3].style, band(opts.theme.dim));

    // The output, nothing else: the command is the title, and exit 0 says
    // nothing the `✔` does not.
    assert_eq!(body_rows(&text, &opts), ["container-a"]);
    assert!(text.last().is_some_and(String::is_empty), "the gap");
    assert!(text[text.len() - 2].starts_with('╰'), "{text:?}");
}

#[test]
fn the_meta_stays_on_the_right_edge_even_when_narrow() {
    let opts = opts(30);
    let mut c = call(
        "read_file",
        "a/very/long/path/that/wont/fit/in/thirty/cells.rs",
        ToolStatus::Ok,
        "x",
    );
    c.duration_ms = Some(40);
    let text = text_of(&render(&c, 30, &opts, 0, false));
    let top = &text[0];
    assert_eq!(display_width(top), 29, "{top}");
    // The arg yields first: the glyph, the name and the duration survive.
    assert!(
        top.starts_with(&format!("╭─ {} read  a/", opts.glyphs.tool_ok)),
        "{top}"
    );
    assert!(
        top.ends_with(&format!(" {} ─╮", short_duration(40))),
        "{top}"
    );
    assert!(top.contains(opts.glyphs.ellipsis), "{top}");
}

#[test]
fn the_glyph_tone_follows_the_outcome() {
    let opts = opts(60);
    for (status, tone) in [
        (ToolStatus::Running, opts.theme.accent),
        (ToolStatus::Ok, opts.theme.green),
        (ToolStatus::Error, opts.theme.red),
        (ToolStatus::Denied, opts.theme.dim),
        (ToolStatus::Backgrounded, opts.theme.violet),
    ] {
        let lines = render(&call("read", "read x", status, "x"), 60, &opts, 0, false);
        assert_eq!(
            lines[0].spans[1].style,
            banded(tone, status, &opts),
            "{status:?}"
        );
    }
}

#[test]
fn collapsed_success_keeps_head_and_tail_and_counts_the_fold() {
    let opts = opts(60);
    let preview = lines_preview(20);
    let c = call("run", "run suite", ToolStatus::Ok, &preview);
    let text = text_of(&render(&c, 60, &opts, 0, false));
    let body = body_rows(&text, &opts);

    // first 6 + fold marker + last 3
    assert_eq!(
        body.len(),
        COLLAPSED_HEAD_LINES + COLLAPSED_TAIL_LINES + 1,
        "{body:?}"
    );
    assert!(body[0].contains("output line 0 "), "{}", body[0]);
    assert!(
        body[COLLAPSED_HEAD_LINES].contains(&rtext::more_lines(11, &opts)),
        "{}",
        body[COLLAPSED_HEAD_LINES]
    );
    assert!(
        body[COLLAPSED_HEAD_LINES + 1].contains("output line 17 "),
        "{}",
        body[COLLAPSED_HEAD_LINES + 1]
    );
    assert!(body[9].contains("output line 19 "), "{}", body[9]);
    let joined = text.join("\n");
    assert!(!joined.contains("output line 6 "), "{joined}");
    assert!(!joined.contains("output line 16 "), "{joined}");
}

#[test]
fn collapsed_failure_keeps_only_the_tail_and_closes_on_the_exit_code() {
    let opts = opts(60);
    let preview = format!("{}\n[exit code 1]", lines_preview(20));
    let mut c = call("run", "run suite", ToolStatus::Error, &preview);
    c.duration_ms = Some(12_000);
    let text = text_of(&render(&c, 60, &opts, 0, false));
    let body = body_rows(&text, &opts);

    // marker on top, the last 8 lines, the exit code.
    assert_eq!(body.len(), ERROR_TAIL_LINES + 2, "{body:?}");
    assert!(
        body[0].contains(&rtext::more_lines(12, &opts)),
        "{}",
        body[0]
    );
    assert!(body[1].contains("output line 12 "), "{}", body[1]);
    assert!(body[8].contains("output line 19 "), "{}", body[8]);
    assert_eq!(body[9], "Exited with code 1");

    let fail = opts.glyphs.fail;
    let dur = short_duration(12_000);
    assert!(
        text[0].starts_with(&format!("╭─ {fail} run  suite")),
        "{}",
        text[0]
    );
    assert!(text[0].ends_with(&format!(" {dur} ─╮")), "{}", text[0]);
    assert!(
        !text.join("\n").contains("[exit code"),
        "the exit marker is consumed by the last row, not shown raw"
    );
}

#[test]
fn a_short_output_needs_no_marker() {
    let opts = opts(60);
    let preview = lines_preview(2);
    let c = call("run", "run suite", ToolStatus::Ok, &preview);
    let text = text_of(&render(&c, 60, &opts, 0, false));
    assert!(text.iter().all(|l| !l.contains("ctrl+o")), "{text:?}");
}

#[test]
fn an_empty_or_whitespace_preview_is_a_bare_card() {
    let opts = opts(80);
    for preview in ["", "   \n\n  \n"] {
        let c = call("bash", "bash true", ToolStatus::Error, preview);
        let text = text_of(&render(&c, 80, &opts, 0, false));
        let content: Vec<&String> = text.iter().filter(|l| !l.is_empty()).collect();
        assert_eq!(content.len(), 2, "preview {preview:?}: the two edges alone");
        assert!(body_rows(&text, &opts).is_empty(), "{text:?}");
        assert!(content[0].contains(opts.glyphs.fail), "{}", content[0]);
    }
}

#[test]
fn ansi_escapes_are_stripped_and_cannot_restyle_the_card() {
    let opts = opts(60);
    let preview = "\u{1b}[32mgreen text\u{1b}[0m\n\u{1b}[1;31mred bold\u{1b}[0m";
    let c = call("run", "run suite", ToolStatus::Ok, preview);
    let lines = render(&c, 60, &opts, 0, false);
    let joined = text_of(&lines).join("\n");
    assert!(joined.contains("green text"), "{joined}");
    assert!(joined.contains("red bold"), "{joined}");
    assert!(
        !joined.contains('\u{1b}'),
        "raw escapes must never reach a span"
    );

    // The frame is painted by US — not by the program…
    assert_eq!(lines[1].spans[0].content, opts.glyphs.vline);
    assert_eq!(
        lines[1].spans[0].style,
        banded(opts.theme.border, ToolStatus::Ok, &opts)
    );
    // …while the program's text is plain fg.
    assert_eq!(
        lines[1].spans[2].style,
        banded(opts.theme.fg, ToolStatus::Ok, &opts)
    );
}

/// grep's and rg's `path:line:` reads as a location.
#[test]
fn a_location_prefix_is_cyan() {
    let opts = opts(80);
    let c = call(
        "bash",
        "bash rg -n x",
        ToolStatus::Ok,
        "src/a.rs:66: let x = 1;\nplain line\nhttp://example.com:8080/",
    );
    let lines = render(&c, 80, &opts, 0, false);
    let band = |style| banded(style, ToolStatus::Ok, &opts);
    assert_eq!(lines[1].spans[2].content, "src/a.rs:66: ");
    assert_eq!(lines[1].spans[2].style, band(opts.theme.cyan));
    assert_eq!(lines[1].spans[3].style, band(opts.theme.fg));
    assert_eq!(lines[2].spans[2].style, band(opts.theme.fg));
    assert_eq!(
        lines[3].spans[2].style,
        band(opts.theme.fg),
        "a URL is no location"
    );
}

#[test]
fn ascii_mode_falls_back_on_plain_glyphs() {
    let opts = ascii_opts(60);
    let mut c = call(
        "bash",
        "bash cargo test",
        ToolStatus::Error,
        "test failed\n[exit code 101]",
    );
    c.duration_ms = Some(40);
    let text = text_of(&render(&c, 60, &opts, 0, false));
    assert!(
        text[0].starts_with("+- x bash  cargo test -"),
        "{}",
        text[0]
    );
    assert!(text[0].ends_with(" 0.1s -+"), "{}", text[0]);
    assert_eq!(
        body_rows(&text, &opts),
        ["test failed", "Exited with code 101"]
    );
    assert!(text[text.len() - 2].starts_with("+---"), "{text:?}");
}

#[test]
fn a_timed_out_command_closes_on_timed_out_not_on_a_marker_or_a_code() {
    let opts = ascii_opts(60);
    let c = call(
        "bash",
        "bash sleep 30",
        ToolStatus::Error,
        "started\n[timed out after 1s, killed]",
    );
    let text = text_of(&render(&c, 60, &opts, 0, false));
    assert_eq!(body_rows(&text, &opts), ["started", "Timed out"]);
    assert!(
        !text.iter().any(|row| row.contains("timed out after")),
        "{text:?}"
    );
}

#[test]
fn denied_calls_say_denied_in_a_dim_tone() {
    let opts = opts(80);
    let c = call("bash", "bash rm -rf /", ToolStatus::Denied, "Denied");
    let lines = render(&c, 80, &opts, 0, false);
    let text = text_of(&lines);
    assert!(text[0].ends_with(" denied ─╮"), "{}", text[0]);
    // A refused call is quiet, and its title still shows what it would have run.
    assert_eq!(
        lines[0].spans[1].style,
        banded(opts.theme.dim, ToolStatus::Denied, &opts)
    );
    assert!(
        text[0].starts_with(&format!("╭─ {} bash  rm -rf /", opts.glyphs.disabled)),
        "{}",
        text[0]
    );
    assert_eq!(body_rows(&text, &opts), ["Denied"]);
}

#[test]
fn backgrounded_calls_show_the_background_outcome() {
    let opts = opts(80);
    let mut c = call(
        "bash",
        "bash sleeper",
        ToolStatus::Backgrounded,
        "task t1 running in background",
    );
    c.duration_ms = Some(107_000);
    let lines = render(&c, 80, &opts, 0, false);
    let text = text_of(&lines);
    let bg = rtext::in_background();
    let dur = short_duration(107_000);
    let sep = opts.glyphs.dot_sep;
    assert!(
        text[0].starts_with(&format!("╭─ {} bash  sleeper", opts.glyphs.running)),
        "{}",
        text[0]
    );
    assert!(
        text[0].ends_with(&format!(" {bg}{sep}{dur} ─╮")),
        "{}",
        text[0]
    );
    assert_eq!(
        lines[0].spans[1].style,
        banded(opts.theme.violet, ToolStatus::Backgrounded, &opts)
    );
    assert!(
        body_rows(&text, &opts)
            .iter()
            .any(|l| l.contains("task t1 running in background")),
        "{text:?}"
    );
}

#[test]
fn a_running_write_shows_the_content_it_is_writing() {
    // The whole point of streaming a writing tool: the user watches the file
    // arrive. A running call whose arguments are the content must draw all of
    // it, not the first line of it.
    let opts = opts(80);
    let mut c = running("write", "write x.rs", "");
    c.preview = "";
    c.streamed = None;
    // Before anything arrives the title names the target and no content is
    // drawn.
    let empty = text_of(&render(&c, 80, &opts, 0, false));
    assert!(
        empty[0].contains("write  x.rs"),
        "the target is missing: {empty:?}"
    );
    assert!(body_rows(&empty, &opts).is_empty(), "{empty:?}");

    c.preview = r#"{"path":"x.rs","content":"fn main() {\n    println!(\"hi\");\n}"}"#;
    let text = text_of(&render(&c, 80, &opts, 0, false));
    let joined = body_rows(&text, &opts).join("\n");
    for expected in ["fn main()", "println!"] {
        assert!(
            joined.contains(expected),
            "the content being written is missing {expected:?}: {joined:?}"
        );
    }
}

#[test]
fn running_calls_spin_on_the_anim_frame() {
    let opts = opts(80);
    let mut c = call("bash", "bash cargo test", ToolStatus::Running, "");
    c.duration_ms = Some(12_000);
    let top_at =
        |frame: u64, o: &RenderOptions| text_of(&render(&c, 80, o, frame, false))[0].clone();
    for (frame, glyph) in [(0, "⠋"), (1, "⠙"), (10, "⠋")] {
        let top = top_at(frame, &opts);
        assert!(top.contains(&format!("{glyph} bash")), "{top}");
    }
    // The elapsed time sits at the right edge, after the swept word.
    assert!(top_at(0, &opts).contains("12s"), "{}", top_at(0, &opts));

    let ascii = ascii_opts(80);
    for (frame, glyph) in [(0, "-"), (1, "\\"), (2, "|"), (3, "/")] {
        let top = top_at(frame, &ascii);
        assert!(top.contains(&format!("{glyph} bash")), "{top}");
    }
}

#[test]
fn an_expanded_bash_call_gets_a_dollar_line_with_syntax_highlighting() {
    let opts = opts(80);
    let c = call("bash", "bash cargo test --release", ToolStatus::Ok, "ok");
    let lines = render(&c, 80, &opts, 0, true);
    let text = text_of(&lines);
    assert_eq!(body_rows(&text, &opts)[0], "$ cargo test --release");
    let span = |content: &str| {
        lines[1]
            .spans
            .iter()
            .find(|s| s.content == content)
            .unwrap_or_else(|| panic!("{content:?} is its own span"))
            .style
    };
    assert_eq!(
        span("cargo"),
        banded(opts.theme.bash_command, ToolStatus::Ok, &opts)
    );
    assert_eq!(
        span("--release"),
        banded(opts.theme.bash_flag, ToolStatus::Ok, &opts)
    );
    // Collapsed, the command is the title alone.
    let collapsed = text_of(&render(&c, 80, &opts, 0, false));
    assert_eq!(body_rows(&collapsed, &opts), ["ok"]);
}

#[test]
fn non_bash_args_are_the_title_tail_not_a_dollar_line() {
    let opts = opts(80);
    let c = call(
        "read_file",
        "read_file crates/x.rs",
        ToolStatus::Ok,
        "42 lines",
    );
    let text = text_of(&render(&c, 80, &opts, 0, false));
    assert!(text[0].contains("read  crates/x.rs"), "{}", text[0]);
    let body = body_rows(&text, &opts);
    assert!(body.iter().all(|l| !l.contains("$ ")), "{body:?}");
    assert_eq!(body[0], "42 lines");
}

#[test]
fn expanded_shows_everything_wrapped() {
    let opts = opts(60);
    let preview = lines_preview(20);
    let c = call("run", "run suite", ToolStatus::Ok, &preview);
    let text = text_of(&render(&c, 60, &opts, 0, true));
    let body = body_rows(&text, &opts);
    assert!(
        body.len() > 20,
        "expanded output must show it all: {}",
        body.len()
    );
    assert!(body.iter().any(|l| l.contains("output line 19")));
    assert!(
        body.iter().all(|l| !l.contains('…')),
        "expanded rows wrap instead of being cut"
    );
    assert!(body.iter().all(|l| !l.contains("ctrl+o")));
}

#[test]
fn expanded_is_still_bounded() {
    let opts = opts(60);
    let preview = lines_preview(5000);
    let c = call("run", "run suite", ToolStatus::Ok, &preview);
    let text = text_of(&render(&c, 60, &opts, 0, true));
    let body = body_rows(&text, &opts);
    // arg row + EXPANDED_MAX_LINES wrapped rows + the truncation marker.
    assert!(
        body.len() <= EXPANDED_MAX_LINES + 2,
        "an enormous output must stay bounded: {}",
        body.len()
    );
    assert!(
        body.last().expect("last").contains("output truncated"),
        "{:?}",
        body.last()
    );
}

/// The body rows glued back together — they must hold every piece a wrap
/// split mid-word.
fn glued_body(text: &[String], opts: &RenderOptions) -> String {
    body_rows(text, opts).concat()
}

#[test]
fn expanded_bash_wraps_the_whole_command() {
    let opts = opts(40);
    let cmd = "find crates -name '*.rs' -exec grep -n expand {} +";
    let title = format!("bash {cmd}");
    let c = call("bash", &title, ToolStatus::Ok, "one");
    let text = text_of(&render(&c, 40, &opts, 0, true));
    let body = body_rows(&text, &opts);
    // The title truncates; expanded wraps the command across body rows so
    // every piece is on screen.
    assert!(body.len() > 2, "{body:?}");
    assert!(body[0].contains("$ find crates"), "{}", body[0]);
    // Wrap drops the break-point space and re-indents, so compare the pieces
    // glued without spaces.
    let glued = glued_body(&text, &opts).replace(' ', "");
    assert!(glued.contains(&cmd.replace(' ', "")), "{glued}");
    assert!(glued.contains("one"), "{glued}");
    assert!(
        body.iter().all(|l| !l.contains('…')),
        "expanded rows wrap instead of being cut: {body:?}"
    );
}

#[test]
fn expanded_non_bash_spells_out_the_full_arg() {
    let opts = opts(40);
    let arg = "a/very/long/path/that/does/not/fit/inside/forty/cells/at/all.rs";
    let title = format!("read_file {arg}");
    let c = call("read_file", &title, ToolStatus::Ok, "1 line");
    let text = text_of(&render(&c, 40, &opts, 0, true));
    // The title stays a truncated one-line summary…
    assert!(!text[0].contains(arg), "{}", text[0]);
    // …while the expanded body wraps the whole argument before the output.
    let glued = glued_body(&text, &opts);
    assert!(glued.contains(arg), "{glued}");
    assert!(glued.contains("1 line"), "{glued}");
}

#[test]
fn a_denied_cell_expands_to_the_full_refused_command() {
    let opts = opts(30);
    let c = call(
        "bash",
        "bash rm -rf /very/long/path/that/wont/fit",
        ToolStatus::Denied,
        "Denied",
    );
    let text = text_of(&render(&c, 30, &opts, 0, true));
    let glued = glued_body(&text, &opts).replace(' ', "");
    assert!(
        glued.contains("rm-rf/very/long/path/that/wont/fit"),
        "{glued}"
    );
    assert!(glued.contains("Denied"), "{glued}");
}

/// `mockMain` rows 22-27: an edit's diff in the card's shape, its size as the
/// meta.
#[test]
fn a_diff_preview_renders_in_the_card_shape() {
    let opts = opts(80);
    let diff = DiffStat {
        added: 1,
        removed: 1,
    };
    let mut c = call(
        "edit",
        "edit x.rs",
        ToolStatus::Ok,
        "--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n-old\n+new\n",
    );
    c.diff = Some(&diff);
    c.duration_ms = Some(40);
    let lines = render(&c, 80, &opts, 0, false);
    let text = text_of(&lines);

    assert_eq!(
        body_rows(&text, &opts),
        ["1 │ -old", "1 │ +new"].map(|row| format!("  {row}"))
    );
    // The size says more than the milliseconds.
    assert!(text[0].ends_with(" +1 −1 ─╮"), "{}", text[0]);
    // The removed row's band runs from the frame to the frame.
    let row = &lines[1];
    for span in &row.spans[1..row.spans.len() - 1] {
        assert_eq!(
            span.style.bg, opts.theme.diff_removed_bg.bg,
            "{:?}",
            span.content
        );
    }
}

/// ``/Cyrillic at a byte offset the tool-name prefix would split —
/// `title_arg` must not slice mid-char (byte-index panic).
#[test]
fn title_arg_survives_a_multibyte_title() {
    // "ab": 'a','b' are bytes 0-1, '' is bytes 2-4 — a 4-byte name prefix
    // ("read") lands inside it. Slicing `title[..4]` would panic.
    let c = call("read", "ab output", ToolStatus::Ok, "");
    assert_eq!(title_arg(&c), "ab output");

    // A title genuinely starting with the name still strips it.
    let c = call("read", "read src/main.rs", ToolStatus::Ok, "");
    assert_eq!(title_arg(&c), "src/main.rs");
}

#[test]
fn a_running_call_shows_the_output_it_has_produced() {
    let opts = opts(80);
    let c = running(
        "bash",
        "bash cargo build",
        "Compiling pled-harness-tui\nFinished dev\n",
    );
    let text = text_of(&render(&c, 80, &opts, 0, false));
    let body = body_rows(&text, &opts);

    // The bytes received so far — not zero of them, and not the finished
    // cell's all-at-once body — and the cursor on the line still coming.
    assert_eq!(body.len(), 3, "{body:?}");
    assert!(body[0].contains("Compiling pled-harness-tui"), "{body:?}");
    assert!(body[1].contains("Finished dev"), "{body:?}");
}

#[test]
fn a_live_body_marks_its_last_line_as_still_arriving() {
    let opts = opts(80);
    let out = "first\nsecond line of output";
    let live_text = text_of(&render(
        &running("read", "read x.rs", out),
        80,
        &opts,
        0,
        false,
    ));
    let live = body_rows(&live_text, &opts);
    let done_text = text_of(&render(
        &call("read", "read x.rs", ToolStatus::Ok, out),
        80,
        &opts,
        0,
        false,
    ));
    let done = body_rows(&done_text, &opts);

    let cursor = stream::live_cursor(&opts);
    let live_tail = live.last().cloned().unwrap_or_default();
    let done_tail = done.last().cloned().unwrap_or_default();
    assert!(done_tail.contains("second line of output"), "{done_tail:?}");
    assert!(
        live_tail.ends_with(cursor),
        "the live tail is marked: {live_tail:?}"
    );
    assert_ne!(live_tail, done_tail);
    assert!(
        !done_tail.ends_with(cursor),
        "a finished body must not look live"
    );
}

#[test]
fn a_trailing_newline_puts_the_cursor_on_the_line_being_written() {
    let opts = opts(80);
    let c = running("bash", "bash make", "line one\n");
    let text = text_of(&render(&c, 80, &opts, 0, false));
    let body = body_rows(&text, &opts);

    // "line one" is done; the cursor stands on the empty line after it, not
    // on the row above.
    assert_eq!(body.len(), 2, "{body:?}");
    assert!(body[0].contains("line one"), "{body:?}");
    assert_eq!(body[1], stream::live_cursor(&opts));
}

#[test]
fn the_streaming_cap_is_shown_on_the_cell() {
    let opts = opts(80);
    let c = running_capped("tail of the log\n", 3_200);
    let text = text_of(&render(&c, 80, &opts, 0, false));
    let body = body_rows(&text, &opts);
    let cap = crate::state::transcript::MAX_TOOL_STREAM_CHARS;

    // A silently shortened body is indistinguishable from the whole of it.
    assert!(
        body[0].contains(&format!("3200 characters above the {cap}-character")),
        "{body:?}"
    );
    assert!(body[1].contains("tail of the log"), "{body:?}");
}

#[test]
fn ctrl_o_expands_a_live_body_the_same_way_it_expands_a_finished_one() {
    let opts = opts(80);
    let log = lines_preview(20);
    let cells = |expanded: bool| {
        let text = text_of(&render(
            &running("bash", "bash make", &log),
            80,
            &opts,
            0,
            expanded,
        ));
        body_rows(&text, &opts)
    };
    let (collapsed, expanded) = (cells(false), cells(true));

    let hidden = 20 - COLLAPSED_HEAD_LINES - COLLAPSED_TAIL_LINES;
    assert!(
        collapsed
            .iter()
            .any(|l| l.contains(&rtext::more_lines(hidden, &opts))),
        "{collapsed:?}"
    );
    assert!(
        !expanded
            .iter()
            .any(|l| l.contains(&rtext::more_lines(hidden, &opts))),
        "{expanded:?}"
    );
    assert!(
        expanded.len() > collapsed.len(),
        "{} vs {}",
        expanded.len(),
        collapsed.len()
    );
    assert!(
        expanded.iter().any(|l| l.contains("output line 19")),
        "{expanded:?}"
    );
}
