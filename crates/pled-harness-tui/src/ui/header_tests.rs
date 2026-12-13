use super::*;
use pled_harness_render::{ColorMode, RenderOptions, Theme};

fn info() -> HeaderInfo {
    HeaderInfo {
        version: "0.1.0".to_string(),
        day: 0,
        mascot: mascot::MascotKind::Pacman,
        truecolor: true,
        place: HeaderPlace {
            cwd: "~/Documents/zed/codeapp".to_string(),
            branch: Some("dev".to_string()),
            session: "3f2a".to_string(),
        },
    }
}

fn text(line: &Line<'_>) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

fn joined(lines: &[Line<'_>]) -> String {
    lines.iter().map(text).collect::<Vec<_>>().join("\n")
}

const ROW: &str = "pled  ~/Documents/zed/codeapp  dev  ·  session 3f2a";

/// `mockMain` row 0: the row from column 1, then a blank row.
#[test]
fn a_transcript_with_cells_gets_the_single_header_row() {
    let opts = RenderOptions::with_theme_color(87, false, Theme::truecolor(), ColorMode::Truecolor);
    let lines = render(&info(), 87, &opts, 0, u64::MAX, false);
    assert_eq!(lines.len(), 2);
    assert_eq!(text(&lines[0]), format!(" {ROW}"));
    assert!(lines[1].spans.is_empty());
    let style_of = |needle: &str| {
        lines[0]
            .spans
            .iter()
            .find(|s| s.content.contains(needle))
            .map(|s| s.style)
            .unwrap()
    };
    let theme = &opts.theme;
    assert_eq!(style_of("pled").fg, theme.accent.fg);
    assert!(
        style_of("pled")
            .add_modifier
            .contains(ratatui::style::Modifier::BOLD)
    );
    assert_eq!(style_of("codeapp"), theme.dim);
    assert_eq!(style_of("dev"), theme.green);
    assert_eq!(style_of("session"), theme.faint);
}

#[test]
fn the_header_row_is_cut_to_the_width() {
    let opts = RenderOptions::new(30, false);
    let lines = render(&info(), 30, &opts, 0, u64::MAX, false);
    let row = text(&lines[0]);
    assert_eq!(pled_harness_render::display_width(&row), 30, "{row}");
    assert!(row.ends_with('…'), "{row}");
}

#[test]
fn unknown_place_parts_are_left_out() {
    let mut info = info();
    info.place = HeaderPlace::default();
    let opts = RenderOptions::new(80, false);
    let lines = render(&info, 80, &opts, 0, u64::MAX, false);
    assert_eq!(text(&lines[0]), " pled");
}

#[test]
fn the_place_comes_from_the_session() {
    let meta = pled_harness_types::SessionMeta {
        git_branch: Some("main".into()),
        effort: pled_harness_types::Effort::High,
        mode: pled_harness_types::state::Mode::Build,
        ..pled_harness_types::SessionMeta::new(
            pled_harness_types::SessionId::new("pled-1a2b3c4d-3f2a"),
            "/srv/project".into(),
            pled_harness_types::ModelRoute::new("p", "m"),
        )
    };
    let place = HeaderPlace::of(&meta);
    assert_eq!(place.session, "3f2a");
    assert_eq!(place.branch.as_deref(), Some("main"));
    assert_eq!(place.cwd, "/srv/project");
}

#[test]
fn the_welcome_banner_shows_mascot_row_and_byline_once() {
    let opts = RenderOptions::new(100, false);
    let lines = render(&info(), 100, &opts, 0, u64::MAX, true);
    let all = joined(&lines);
    assert_eq!(all.matches(ROW).count(), 1, "{all}");
    let byline = format!("{} · v0.1.0", t!("tui-header-byline"));
    assert_eq!(all.matches(&byline).count(), 1);
    assert_eq!(lines.len(), mascot::HEIGHT + 1);
}

#[test]
fn the_welcome_banner_shows_the_phrase_of_the_day_right_aligned() {
    let opts = RenderOptions::new(120, false);
    let lines = render(&info(), 120, &opts, 0, u64::MAX, true);
    let phrase = crate::ui::phrases::translated_phrase_of_the_day(0);
    let row = lines
        .iter()
        .map(text)
        .find(|t| t.contains(ROW))
        .expect("title row");
    assert!(row.contains(&phrase), "phrase missing: {row}");
    assert_eq!(pled_harness_render::display_width(row.trim_end()), 120);
}

#[test]
fn a_narrow_welcome_drops_the_phrase_but_keeps_the_byline() {
    let opts = RenderOptions::new(70, false);
    let lines = render(&info(), 70, &opts, 0, u64::MAX, true);
    let all = joined(&lines);
    assert!(all.contains(&t!("tui-header-byline")));
    assert!(!all.contains(&crate::ui::phrases::translated_phrase_of_the_day(0)));
    assert!(
        lines
            .iter()
            .all(|l| pled_harness_render::display_width(&text(l)) <= 70)
    );
}

#[test]
fn a_tiny_welcome_drops_the_mascot() {
    let opts = RenderOptions::new(80, false);
    let lines = render(&info(), 30, &opts, 0, u64::MAX, true);
    assert_eq!(lines.len(), 3);
    assert!(text(&lines[0]).starts_with(" pled"));
    assert_eq!(pled_harness_render::display_width(&text(&lines[0])), 30);
}

#[test]
fn the_welcome_cascade_reveals_rows_top_down() {
    let opts = RenderOptions::new(100, false);
    let at = |welcome_ms: u64| joined(&render(&info(), 100, &opts, 0, welcome_ms, true));

    // The height never changes, only the content does.
    let blank_rows = |welcome_ms: u64| {
        render(&info(), 100, &opts, 0, welcome_ms, true)
            .iter()
            .filter(|l| l.spans.iter().all(|s| s.content.trim().is_empty()))
            .count()
    };
    assert_eq!(blank_rows(0), mascot::HEIGHT + 1);
    assert_eq!(blank_rows(2 * super::CASCADE_ROW_MS), mascot::HEIGHT - 1);

    let early = at(0);
    assert!(!early.contains(ROW));
    assert!(!early.contains(&t!("tui-header-byline")));

    let mid = at(super::CASCADE_ROW_MS * (mascot::HEIGHT as u64 + 1));
    assert!(mid.contains(ROW));
    assert!(!mid.contains(&t!("tui-header-byline")));

    let done = at(crate::state::WELCOME_ANIM_MS);
    assert!(done.contains(ROW));
    assert!(done.contains(&t!("tui-header-byline")));
}

#[test]
fn header_carries_no_model_text() {
    let opts = RenderOptions::new(100, false);
    for welcome in [true, false] {
        let all = joined(&render(&info(), 100, &opts, 0, u64::MAX, welcome));
        assert!(!all.contains("/model"));
        assert!(!all.contains("effort"));
        assert!(!all.contains("Using"));
    }
}
