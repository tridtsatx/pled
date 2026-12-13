//! Painting the settings screen, cell for cell after the approved mockup
//! (`mockSettings`): title and `/settings` on the top border, a search line,
//! the tab row, a rule, the groups column and the rows, a rule, the fixed
//! three-line description, the hint row.
//!
//! Every row sits at a fixed offset from the edges, so the layout never jumps
//! as the selection moves. A short area drops the blank padding rows first; an
//! area too small for any list keeps only the frame. Nothing is drawn outside
//! the area it was handed.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{Block, Borders};

use pled_harness_config::registry::SettingsTab;
use pled_harness_i18n::t;
use pled_harness_render::wrap::truncate_to_width;
use pled_harness_render::{RenderOptions, display_width};
use pled_harness_types::Config;

use super::model::{self, SettingsState};
use super::{catalog, tabs, text};

#[path = "draw_rows.rs"]
mod rows;

#[cfg(test)]
#[path = "draw_tests.rs"]
mod draw_tests;

const RIGHT_TITLE: &str = "/settings";
/// The column the rows' values start at, counted from the row's pointer.
const VALUE_COLUMN: u16 = 36;
/// Width of the groups column (border to separator) on a roomy screen.
const GROUP_COLUMN: u16 = 20;
/// Below this height the blank padding rows go.
const ROOMY_HEIGHT: u16 = 17;
/// Below these the frame is all that is drawn.
const MIN_HEIGHT: u16 = 11;
const MIN_WIDTH: u16 = 40;

/// Where everything goes inside an area.
#[derive(Clone, Copy, Debug)]
struct Geometry {
    area: Rect,
    tabs_y: u16,
    rule_top: u16,
    list_y: u16,
    list_h: u16,
    rule_bottom: u16,
    desc_y: u16,
    hint_y: u16,
    /// The `│` between groups and rows.
    sx: u16,
    /// The rows' pointer column.
    rx: u16,
    /// One past the last cell a row may paint.
    row_end: u16,
    value_x: u16,
}

impl Geometry {
    fn new(area: Rect) -> Option<Self> {
        if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
            return None;
        }
        let (x, y, w, h) = (area.x, area.y, area.width, area.height);
        // Roomy: a blank row above the list, above the hint and under it.
        let (list_y, rule_bottom, hint_y) = if h >= ROOMY_HEIGHT {
            (y + 5, y + h - 8, y + h - 3)
        } else {
            (y + 4, y + h - 6, y + h - 2)
        };
        let sx = x + GROUP_COLUMN.min(w / 4);
        let rx = sx + 2;
        let row_end = x + w - 2;
        let row_w = row_end.saturating_sub(rx);
        Some(Self {
            area,
            tabs_y: y + 2,
            rule_top: y + 3,
            list_y,
            list_h: rule_bottom.saturating_sub(list_y),
            rule_bottom,
            desc_y: rule_bottom + 1,
            hint_y,
            sx,
            rx,
            row_end,
            value_x: rx + VALUE_COLUMN.min(row_w / 5 * 3),
        })
    }

    /// The left text column, and one past the right one.
    fn text_x(&self) -> (u16, u16) {
        (self.area.x + 2, self.area.right() - 2)
    }
}

/// The list height `area` gives the rows — what a page key pages by.
pub fn list_height(area: Rect) -> usize {
    Geometry::new(area).map_or(1, |g| usize::from(g.list_h).max(1))
}

/// Box-drawing joins, or their ASCII stand-ins.
struct Lines {
    left: &'static str,
    right: &'static str,
    down: &'static str,
    up: &'static str,
    horizontal: &'static str,
    vertical: &'static str,
}

fn lines(opts: &RenderOptions) -> Lines {
    if opts.glyphs.ascii {
        Lines {
            left: "+",
            right: "+",
            down: "+",
            up: "+",
            horizontal: "-",
            vertical: "|",
        }
    } else {
        Lines {
            left: "├",
            right: "┤",
            down: "┬",
            up: "┴",
            horizontal: "─",
            vertical: "│",
        }
    }
}

/// The tab's glyph in the tab row; none under `ascii_only`.
fn tab_icon(tab: SettingsTab, opts: &RenderOptions) -> Option<&'static str> {
    if opts.glyphs.ascii {
        return None;
    }
    Some(match tab {
        SettingsTab::Appearance => "◐",
        SettingsTab::Model => "◆",
        SettingsTab::Input => "⌨",
        SettingsTab::Context => "▤",
        SettingsTab::Files => "▣",
        SettingsTab::Shell => "$",
        SettingsTab::Sandbox => "⛨",
        SettingsTab::Tools => "⚒",
        SettingsTab::Providers => "⇄",
        SettingsTab::Network => "≋",
        SettingsTab::Remote => "⇋",
        SettingsTab::Updates => "↓",
        SettingsTab::Privacy => "◍",
        SettingsTab::Disk => "▥",
        SettingsTab::Plugins => "⧉",
    })
}

fn hint(ui: &SettingsState, opts: &RenderOptions) -> String {
    let ascii = opts.glyphs.ascii;
    if ui.editing().is_some() {
        t!("tui-settings-hint-editing")
    } else if ui.searching() {
        let vertical = if ascii { "up/down" } else { "↑↓" };
        let horizontal = if ascii { "left/right" } else { "←→" };
        t!(
            "tui-settings-hint-searching",
            vertical = vertical,
            horizontal = horizontal
        )
    } else {
        let horizontal = if ascii { "left/right" } else { "←→" };
        t!("tui-settings-hint-normal", horizontal = horizontal)
    }
}

/// Paint `s` at `(x, y)`, never past `end`; returns the column after it.
fn put(buf: &mut Buffer, x: u16, y: u16, end: u16, s: &str, style: Style) -> u16 {
    if x >= end || !buf.area.contains((x, y).into()) {
        return x;
    }
    buf.set_stringn(x, y, s, usize::from(end - x), style).0
}

/// [`put`] with an ellipsis when `s` does not fit.
fn put_cut(buf: &mut Buffer, x: u16, y: u16, end: u16, s: &str, style: Style, ascii: bool) {
    let room = usize::from(end.saturating_sub(x));
    put(buf, x, y, end, &truncate_to_width(s, room, !ascii), style);
}

fn bold(style: Style) -> Style {
    style.add_modifier(Modifier::BOLD)
}

/// The screen into `area`. The host has already cleared it to `panel`.
pub fn draw(
    frame: &mut Frame,
    area: Rect,
    config: &Config,
    ui: &SettingsState,
    opts: &RenderOptions,
) {
    if area.width < 4 || area.height < 3 {
        return;
    }
    frame.render_widget(
        Block::default()
            .borders(Borders::ALL)
            .border_set(crate::ui::chrome::border_set(opts))
            .border_style(opts.theme.border),
        area,
    );
    let buf = frame.buffer_mut();
    draw_titles(buf, area, opts);
    let Some(g) = Geometry::new(area) else {
        return;
    };
    draw_search(buf, &g, ui, opts);
    draw_tabs(buf, &g, ui, opts);
    draw_rules(buf, &g, opts);
    draw_groups(buf, &g, ui, opts);
    rows::draw_rows(buf, &g, config, ui, opts);
    draw_description(buf, &g, config, ui, opts);
    let (x, end) = g.text_x();
    put_cut(
        buf,
        x,
        g.hint_y,
        end,
        &hint(ui, opts),
        opts.theme.faint,
        opts.glyphs.ascii,
    );
}

/// ` Settings ` on the top border at the left, ` /settings ` at the right.
fn draw_titles(buf: &mut Buffer, area: Rect, opts: &RenderOptions) {
    let title = t!("tui-settings-title");
    let end = area.right().saturating_sub(1);
    let x = put(buf, area.x + 2, area.y, end, " ", opts.theme.border);
    let x = put(buf, x, area.y, end, &title, opts.theme.bold);
    let title_end = put(buf, x, area.y, end, " ", opts.theme.border);
    let width = display_width(RIGHT_TITLE) as u16;
    let start = area.right().saturating_sub(4 + width);
    if start > title_end {
        let x = put(buf, start, area.y, end, " ", opts.theme.border);
        let x = put(buf, x, area.y, end, RIGHT_TITLE, opts.theme.faint);
        put(buf, x, area.y, end, " ", opts.theme.border);
    }
}

/// `⌕ query█` and the hit count, on the row above the tabs, while a search
/// runs.
fn draw_search(buf: &mut Buffer, g: &Geometry, ui: &SettingsState, opts: &RenderOptions) {
    if !ui.searching() {
        return;
    }
    let (x, end) = g.text_x();
    let y = g.area.y + 1;
    let count = match ui.rows().len() {
        0 => t!("tui-settings-match-none"),
        n => t!("tui-settings-match-count", count = n),
    };
    let count_x = end.saturating_sub(display_width(&count) as u16);
    let icon = if opts.glyphs.ascii { "/ " } else { "⌕ " };
    let x = put(buf, x, y, count_x, icon, opts.theme.dim);
    let x = put(buf, x, y, count_x, ui.query(), opts.theme.bold);
    put(
        buf,
        x,
        y,
        count_x,
        " ",
        opts.theme.fg.add_modifier(Modifier::REVERSED),
    );
    put(buf, count_x, y, end, &count, opts.theme.faint);
}

fn draw_tabs(buf: &mut Buffer, g: &Geometry, ui: &SettingsState, opts: &RenderOptions) {
    let shown = ui.shown_tab();
    let bar: Vec<tabs::Tab> = SettingsTab::ALL
        .iter()
        .map(|&tab| {
            let mut label = match tab_icon(tab, opts) {
                Some(icon) => format!("{icon} {}", catalog::tab_label(tab)),
                None => catalog::tab_label(tab),
            };
            let count = ui.tab_count(tab);
            if let Some(n) = count.filter(|n| *n > 0) {
                label.push_str(&format!(" ({n})"));
            }
            tabs::Tab {
                label,
                active: tab == shown,
                muted: count == Some(0),
            }
        })
        .collect();
    let (mut x, end) = g.text_x();
    let window = tabs::window(&bar, usize::from(end - x), opts.glyphs.ellipsis);
    if window.clipped_left {
        x = put(buf, x, g.tabs_y, end, opts.glyphs.ellipsis, opts.theme.dim);
    }
    for tab in &bar[window.range.clone()] {
        let style = if tab.active {
            bold(opts.theme.selected_bg.patch(opts.theme.accent))
        } else if tab.muted {
            opts.theme.faint
        } else {
            opts.theme.dim
        };
        x = put(buf, x, g.tabs_y, end, &format!(" {} ", tab.label), style) + 1;
    }
    if window.clipped_right {
        put(buf, x, g.tabs_y, end, opts.glyphs.ellipsis, opts.theme.dim);
    }
}

/// The two rules across the frame and the `│` between groups and rows.
fn draw_rules(buf: &mut Buffer, g: &Geometry, opts: &RenderOptions) {
    let l = lines(opts);
    let style = opts.theme.border;
    let (left, right) = (g.area.x, g.area.right() - 1);
    for (y, join) in [(g.rule_top, l.down), (g.rule_bottom, l.up)] {
        put(buf, left, y, right + 1, l.left, style);
        for x in left + 1..right {
            put(buf, x, y, right, l.horizontal, style);
        }
        put(buf, right, y, right + 1, l.right, style);
        put(buf, g.sx, y, right, join, style);
    }
    for y in g.rule_top + 1..g.rule_bottom {
        put(buf, g.sx, y, right, l.vertical, style);
    }
}

fn draw_groups(buf: &mut Buffer, g: &Geometry, ui: &SettingsState, opts: &RenderOptions) {
    let runs = ui.group_runs();
    let selected = runs
        .iter()
        .position(|run| run.contains(&ui.cursor()))
        .unwrap_or(0);
    let window = model::visible_range(0, selected, runs.len(), usize::from(g.list_h));
    let bg_x = g.area.x + 1;
    for (line, index) in window.enumerate() {
        let y = g.list_y + line as u16;
        let name = catalog::group_name(ui.rows()[runs[index].start].group);
        let style = if index == selected {
            buf.set_style(Rect::new(bg_x, y, g.sx - bg_x, 1), opts.theme.selected_bg);
            bold(opts.theme.accent)
        } else {
            opts.theme.fg
        };
        put_cut(
            buf,
            g.area.x + 2,
            y,
            g.sx - 1,
            &name,
            style,
            opts.glyphs.ascii,
        );
    }
}

/// Three lines, always three: the description (or why a value was refused),
/// the detail, and `default: … · config key: …`.
fn draw_description(
    buf: &mut Buffer,
    g: &Geometry,
    config: &Config,
    ui: &SettingsState,
    opts: &RenderOptions,
) {
    let (x, end) = g.text_x();
    let ascii = opts.glyphs.ascii;
    let theme = &opts.theme;
    let Some(row) = ui.selected() else {
        if ui.searching() {
            put_cut(
                buf,
                x,
                g.desc_y,
                end,
                &t!("tui-settings-no-match-hint"),
                theme.fg,
                ascii,
            );
        }
        return;
    };
    let entry = row.entry;
    match ui.error() {
        Some(error) => put_cut(buf, x, g.desc_y, end, error, theme.red, ascii),
        None => put_cut(
            buf,
            x,
            g.desc_y,
            end,
            &catalog::entry_summary(entry),
            theme.fg,
            ascii,
        ),
    }
    put_cut(
        buf,
        x,
        g.desc_y + 1,
        end,
        &text::detail(entry),
        theme.dim,
        ascii,
    );
    put_cut(
        buf,
        x,
        g.desc_y + 2,
        end,
        &text::footer(entry, config, opts.glyphs.dot_sep),
        theme.faint,
        ascii,
    );
}
