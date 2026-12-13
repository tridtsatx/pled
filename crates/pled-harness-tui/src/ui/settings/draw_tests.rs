//! What the screen puts where, checked against the mockup's coordinates
//! (`mockSettings`: a 120x27 terminal, the box at x=1, 118 wide).

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pled_harness_config::registry;
use pled_harness_types::Config;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::*;
use crate::ui::settings::model::on_key;

/// Pinned to a truecolor theme: the assertions read styles, which the
/// ambient `COLORTERM` would otherwise decide.
fn opts(width: u16, ascii: bool) -> RenderOptions {
    RenderOptions::with_theme_color(
        width,
        ascii,
        pled_harness_render::Theme::truecolor(),
        pled_harness_render::ColorMode::Truecolor,
    )
}

/// The mockup's frame: a 120x27 screen, the box one column in from each edge.
const SCREEN: (u16, u16) = (120, 27);
const BOX: Rect = Rect {
    x: 1,
    y: 0,
    width: 118,
    height: 27,
};

fn buffer(
    config: &Config,
    ui: &SettingsState,
    screen: (u16, u16),
    area: Rect,
    ascii: bool,
) -> Buffer {
    let opts = opts(screen.0, ascii);
    let mut terminal = Terminal::new(TestBackend::new(screen.0, screen.1)).expect("terminal");
    terminal
        .draw(|frame| {
            crate::ui::overlays::clear_panel(frame, area, &opts);
            draw(frame, area, config, ui, &opts);
        })
        .expect("draw");
    terminal.backend().buffer().clone()
}

fn rows(buf: &Buffer) -> Vec<String> {
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect()
}

/// The text starting at column `x` of row `y`, `len` cells long.
fn at(buf: &Buffer, x: u16, y: u16, len: u16) -> String {
    (x..x + len).map(|x| buf[(x, y)].symbol()).collect()
}

fn style_at(buf: &Buffer, x: u16, y: u16) -> Style {
    buf[(x, y)].style()
}

fn mockup_images() -> (Config, SettingsState, Buffer) {
    let config = Config::default();
    let ui = SettingsState::focused("ui.images");
    let buf = buffer(&config, &ui, SCREEN, BOX, false);
    (config, ui, buf)
}

#[test]
fn render_120x27_matches_the_mockup_layout() {
    let (_, _, buf) = mockup_images();
    let theme = pled_harness_render::Theme::truecolor();
    let dump = rows(&buf).join("\n");
    println!("{dump}");

    // Title and right title on the top border.
    assert_eq!(at(&buf, 1, 0, 3), "╭─ ");
    assert_eq!(at(&buf, 4, 0, 8), "Settings");
    assert_eq!(style_at(&buf, 4, 0).fg, theme.bold.fg);
    assert_eq!(at(&buf, 106, 0, 13), " /settings ─╮");
    assert_eq!(style_at(&buf, 107, 0).fg, theme.faint.fg);

    // Tabs from x=3, the open one accent bold on the selection bar.
    assert_eq!(at(&buf, 3, 2, 14), " ◐ Appearance ");
    assert_eq!(at(&buf, 18, 2, 9), " ◆ Model ");
    // Ten tabs no longer fit 120 columns: the bar windows around the open tab
    // and marks the hidden tail with an ellipsis.
    assert!(
        dump.lines()
            .nth(2)
            .is_some_and(|r| r.contains(" ⧉ Plugins ") || r.contains('…'))
    );
    let active = style_at(&buf, 5, 2);
    assert_eq!(active.fg, theme.accent.fg);
    assert_eq!(active.bg, theme.selected_bg.bg);
    assert!(active.add_modifier.contains(Modifier::BOLD));
    assert_eq!(style_at(&buf, 20, 2).fg, theme.dim.fg);

    // The rules and the column separator.
    assert_eq!(at(&buf, 1, 3, 1), "├");
    assert_eq!(at(&buf, 21, 3, 1), "┬");
    assert_eq!(at(&buf, 118, 3, 1), "┤");
    for y in 4..19 {
        assert_eq!(at(&buf, 21, y, 1), "│", "row {y}");
    }
    assert_eq!(at(&buf, 21, 19, 1), "┴");

    // Groups at x=3 from row 5; the selected one on the bar from x=2.
    for (i, name) in ["Theme", "Transcript", "Images", "Motion"]
        .iter()
        .enumerate()
    {
        assert_eq!(at(&buf, 3, 5 + i as u16, name.len() as u16), *name);
    }
    assert_eq!(style_at(&buf, 2, 7).bg, theme.selected_bg.bg);
    assert_eq!(style_at(&buf, 20, 7).bg, theme.selected_bg.bg);
    assert_ne!(style_at(&buf, 21, 7).bg, theme.selected_bg.bg);
    assert_eq!(style_at(&buf, 3, 7).fg, theme.accent.fg);
    assert_eq!(style_at(&buf, 3, 5).fg, theme.fg.fg);

    // The selected row: pointer at 23, label at 25, `◂ value ▸` at 57.
    assert_eq!(at(&buf, 23, 5, 2), "❯ ");
    assert_eq!(at(&buf, 25, 5, 13), "Inline images");
    assert_eq!(at(&buf, 57, 5, 8), "◂ auto ▸");
    assert_eq!(style_at(&buf, 59, 5).fg, theme.bold.fg);
    assert_eq!(style_at(&buf, 57, 5).fg, theme.faint.fg);
    assert_eq!(style_at(&buf, 22, 5).bg, theme.selected_bg.bg);
    assert_eq!(style_at(&buf, 116, 5).bg, theme.selected_bg.bg);
    assert_ne!(style_at(&buf, 117, 5).bg, theme.selected_bg.bg);

    // The three description lines and the hint.
    let entry = registry::find_entry("ui.images").expect("ui.images");
    assert_eq!(
        at(&buf, 3, 20, entry.summary().chars().count() as u16),
        entry.summary()
    );
    assert_eq!(style_at(&buf, 3, 20).fg, theme.fg.fg);
    assert_eq!(style_at(&buf, 3, 21).fg, theme.dim.fg);
    let footer = "default: auto · config key: ui.images";
    assert_eq!(at(&buf, 3, 22, footer.chars().count() as u16), footer);
    assert_eq!(style_at(&buf, 3, 22).fg, theme.faint.fg);
    let hint = "enter/space change   ←→ tabs   tab groups   type to search   esc close";
    assert_eq!(at(&buf, 3, 24, hint.chars().count() as u16), hint);
    assert_eq!(style_at(&buf, 3, 24).fg, theme.faint.fg);
    // Rows 1, 4, 23 and 25 stay blank inside the frame.
    for y in [1, 23, 25] {
        assert_eq!(at(&buf, 2, y, 116).trim(), "", "row {y}");
    }
    assert_eq!(at(&buf, 2, 4, 19).trim(), "");
    assert_eq!(at(&buf, 1, 26, 1), "╰");
}

#[test]
fn a_changed_value_is_yellow_with_its_default() {
    let mut config = Config::default();
    config.ui.auto_copy = false;
    let ui = SettingsState::focused("ui.mouse");
    let buf = buffer(&config, &ui, SCREEN, BOX, false);
    let theme = pled_harness_render::Theme::truecolor();
    // `Mouse` group: Mouse Support (selected), then Auto Copy.
    assert_eq!(at(&buf, 25, 6, 9), "Auto Copy");
    assert_eq!(at(&buf, 59, 6, 3), "off");
    assert_eq!(style_at(&buf, 59, 6).fg, theme.yellow.fg);
    assert_eq!(at(&buf, 64, 6, 13), "(default: on)");
    assert_eq!(style_at(&buf, 64, 6).fg, theme.faint.fg);
    // The unchanged selected row has no default note.
    assert_eq!(at(&buf, 57, 5, 6), "◂ on ▸");
    assert_eq!(at(&buf, 63, 5, 10).trim(), "");
}

#[test]
fn a_search_shows_the_query_and_per_tab_counts() {
    let config = Config::default();
    let mut ui = SettingsState::new();
    for c in "timeout".chars() {
        on_key(
            &mut ui,
            KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE),
            &config,
            14,
        );
    }
    let buf = buffer(&config, &ui, SCREEN, BOX, false);
    let text = rows(&buf);
    assert_eq!(at(&buf, 3, 1, 9), "⌕ timeout");
    let count = format!("{} matches", ui.rows().len());
    assert!(
        text[1].trim_end().ends_with(&format!("{count} │")),
        "{}",
        text[1]
    );
    let shell = ui.tab_count(SettingsTab::Shell).unwrap_or(0);
    assert!(
        text[2].contains(&format!("$ Shell ({shell})")),
        "{}",
        text[2]
    );
    // A tab with no hit carries no count and is muted.
    assert!(!text[2].contains("Appearance ("), "{}", text[2]);
    assert!(text[24].contains("esc clear search"), "{}", text[24]);
}

#[test]
fn a_search_with_no_hit_says_so() {
    let config = Config::default();
    let mut ui = SettingsState::new();
    for c in "zzqx".chars() {
        on_key(
            &mut ui,
            KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE),
            &config,
            14,
        );
    }
    let text = rows(&buffer(&config, &ui, SCREEN, BOX, false));
    assert!(text[1].contains("no match"), "{}", text[1]);
    assert!(text[20].contains("no settings match"), "{}", text[20]);
}

#[test]
fn the_text_input_replaces_the_value() {
    let config = Config::default();
    let mut ui = SettingsState::focused("agents.max_turns");
    on_key(
        &mut ui,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        &config,
        14,
    );
    let buf = buffer(&config, &ui, SCREEN, BOX, false);
    assert_eq!(at(&buf, 59, 6, 3), "200");
    assert!(
        style_at(&buf, 62, 6)
            .add_modifier
            .contains(Modifier::REVERSED)
    );
    assert!(rows(&buf)[24].contains("enter save"));
}

#[test]
fn a_refused_value_shows_the_reason_in_red() {
    let config = Config::default();
    let mut ui = SettingsState::focused("agents.max_turns");
    on_key(
        &mut ui,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        &config,
        14,
    );
    on_key(
        &mut ui,
        KeyEvent::new(KeyCode::Char('0'), KeyModifiers::NONE),
        &config,
        14,
    );
    on_key(
        &mut ui,
        KeyEvent::new(KeyCode::Char('0'), KeyModifiers::NONE),
        &config,
        14,
    );
    on_key(
        &mut ui,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        &config,
        14,
    );
    let buf = buffer(&config, &ui, SCREEN, BOX, false);
    assert!(rows(&buf)[20].contains("out of range"));
    assert_eq!(
        style_at(&buf, 3, 20).fg,
        pled_harness_render::Theme::truecolor().red.fg
    );
}

#[test]
fn a_long_group_scrolls_and_marks_the_hidden_rows() {
    let config = Config::default();
    let ui = SettingsState::focused("tools.skill.enabled");
    let buf = buffer(&config, &ui, SCREEN, BOX, false);
    let text = rows(&buf);
    // The last tool sits on the last list row, with rows hidden above it.
    assert!(text[18].contains("Tool: skill"), "{}", text[18]);
    assert_eq!(at(&buf, 116, 5, 1), "↑");
}

#[test]
fn ascii_only_draws_plain_frame_glyphs() {
    let config = Config::default();
    let ui = SettingsState::focused("ui.images");
    let buf = buffer(&config, &ui, SCREEN, BOX, true);
    let text = rows(&buf);
    for y in [0usize, 2, 3, 5, 19, 22, 24, 26] {
        assert!(text[y].is_ascii(), "row {y}: {}", text[y]);
    }
    assert_eq!(at(&buf, 57, 5, 8), "< auto >");
    assert_eq!(at(&buf, 3, 2, 12), " Appearance ");
}

#[test]
fn a_short_area_drops_the_padding_rows() {
    let config = Config::default();
    let ui = SettingsState::focused("ui.images");
    let area = Rect::new(0, 0, 100, 14);
    let buf = buffer(&config, &ui, (100, 14), area, false);
    let text = rows(&buf);
    // List from row 4, rule at 8, description 9..=11, hint 12.
    assert!(text[4].contains("Theme"), "{}", text[4]);
    assert!(text[4].contains("Inline images"), "{}", text[4]);
    assert!(text[8].starts_with('├'), "{}", text[8]);
    assert!(text[11].contains("config key: ui.images"), "{}", text[11]);
    assert!(text[12].contains("esc close"), "{}", text[12]);
    assert_eq!(list_height(area), 4);
    assert_eq!(list_height(BOX), 14);
}

#[test]
fn the_smallest_drawn_area_still_shows_a_row() {
    let config = Config::default();
    let ui = SettingsState::focused("ui.images");
    let area = Rect::new(0, 0, 100, 11);
    assert_eq!(list_height(area), 1);
    let text = rows(&buffer(&config, &ui, (100, 11), area, false));
    assert!(text[4].contains("Inline images"), "{}", text[4]);
    // One row shorter, only the frame is drawn.
    let area = Rect::new(0, 0, 100, 10);
    let text = rows(&buffer(&config, &ui, (100, 10), area, false));
    assert!(text.iter().all(|r| !r.contains("Inline images")));
    assert!(text[0].contains("Settings"));
}

#[test]
fn any_size_draws_without_panicking_and_stays_inside_its_area() {
    let config = Config::default();
    let ui = SettingsState::focused("tools.skill.enabled");
    for width in [1u16, 3, 10, 39, 40, 41, 60, 80, 130] {
        for height in [1u16, 2, 3, 9, 10, 11, 16, 17, 30] {
            let screen = (width + 2, height + 2);
            let area = Rect::new(1, 1, width, height);
            let buf = buffer(&config, &ui, screen, area, false);
            for y in 0..screen.1 {
                for x in 0..screen.0 {
                    if !area.contains((x, y).into()) {
                        assert_eq!(buf[(x, y)].symbol(), " ", "{width}x{height} at {x},{y}");
                    }
                }
            }
        }
    }
}
