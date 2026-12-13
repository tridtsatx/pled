use super::*;
use pled_harness_render::{ColorMode, Theme};

fn opts(ascii: bool) -> RenderOptions {
    RenderOptions::with_theme_color(120, ascii, Theme::truecolor(), ColorMode::Truecolor)
}

fn text(line: &Line<'_>) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

/// Mockup `mockMain` rows 29–30, span by span.
#[test]
fn daemon_notice_matches_the_mockup_rows() {
    let opts = opts(false);
    let lines = render(
        "daemon was running an older build · restarted it, session reattached\n\
         0.4.1 → 0.5.0 · protocol 13 → 14",
        120,
        &opts,
    );
    assert_eq!(lines.len(), 3, "head, one gutter line, blank");

    let head = &lines[0].spans;
    assert_eq!(head.len(), 3);
    assert_eq!(head[0].content, "⚠ ");
    assert_eq!(head[0].style, opts.theme.yellow);
    assert_eq!(head[1].content, "daemon was running an older build");
    assert_eq!(head[1].style, opts.theme.bold);
    assert_eq!(head[2].content, " · restarted it, session reattached");
    assert_eq!(head[2].style, opts.theme.fg);

    let body = &lines[1].spans;
    assert_eq!(body[0].content, " │ ");
    assert_eq!(body[0].style, opts.theme.faint);
    assert_eq!(body[1].content, "0.4.1 → 0.5.0 · protocol 13 → 14");
    assert_eq!(body[1].style, opts.theme.dim);

    assert!(text(&lines[2]).is_empty());
}

#[test]
fn ascii_mode_and_narrow_widths_stay_in_bounds() {
    let opts = opts(true);
    let notice = "daemon is running an older build · left running, a session is busy\n\
                  1.0.0 → 1.1.0 · protocol 14 → 14\n\
                  run `pled daemon stop` once it is idle to switch to this build";
    let lines = render(notice, 120, &opts);
    assert!(text(&lines[0]).starts_with("! daemon is running"));
    assert_eq!(lines.len(), 4);
    for width in [0u16, 1, 3, 10, 24] {
        for line in render(notice, width, &opts) {
            assert!(
                display_width(&text(&line)) <= (width as usize).max(4),
                "width {width}: {:?}",
                text(&line)
            );
        }
    }
}
