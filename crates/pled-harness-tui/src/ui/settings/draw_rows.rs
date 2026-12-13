//! The right column of the settings screen: the cursor's group as
//! `❯ Label  value` rows, the text input in place of a value being typed, and
//! a faint arrow on an edge that hides rows.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;

use pled_harness_i18n::t;
use pled_harness_render::RenderOptions;
use pled_harness_render::wrap::truncate_to_width;
use pled_harness_types::Config;

use super::super::model::{Row, SettingsState};
use super::super::text;
use super::{Geometry, bold, put, put_cut};

pub(super) fn draw_rows(
    buf: &mut Buffer,
    g: &Geometry,
    config: &Config,
    ui: &SettingsState,
    opts: &RenderOptions,
) {
    let group = ui.group_rows();
    let window = ui.window(usize::from(g.list_h));
    for (line, index) in window.clone().enumerate() {
        let y = g.list_y + line as u16;
        let state = match ui.editing() {
            _ if index != ui.cursor() => RowState::Plain,
            Some((buffer, cursor)) => RowState::Editing(buffer, cursor),
            None => RowState::Selected,
        };
        draw_row(buf, g, y, &ui.rows()[index], state, config, opts);
    }
    // More rows than fit: a faint arrow on the edge that hides some.
    let marker_x = g.row_end - 1;
    let faint = opts.theme.faint;
    if window.start > group.start {
        put(
            buf,
            marker_x,
            g.list_y,
            g.row_end,
            opts.glyphs.arrow_up,
            faint,
        );
    }
    if window.end < group.end {
        let y = g.list_y + window.len().saturating_sub(1) as u16;
        put(buf, marker_x, y, g.row_end, opts.glyphs.arrow_down, faint);
    }
}

#[derive(Clone, Copy)]
enum RowState<'a> {
    Plain,
    Selected,
    /// Selected, with the text input open: buffer and cursor.
    Editing(&'a str, usize),
}

/// `❯ Label` and the value at its fixed column: `◂ value ▸` on the selected
/// row, yellow plus `(default: X)` when it differs from the default.
fn draw_row(
    buf: &mut Buffer,
    g: &Geometry,
    y: u16,
    row: &Row,
    state: RowState,
    config: &Config,
    opts: &RenderOptions,
) {
    let ascii = opts.glyphs.ascii;
    let theme = &opts.theme;
    let selected = !matches!(state, RowState::Plain);
    // The rightmost cell stays free for the overflow arrow.
    let end = g.row_end - 1;
    if selected {
        let bar = Rect::new(g.sx + 1, y, g.row_end - g.sx - 1, 1);
        buf.set_style(bar, theme.selected_bg);
    }
    let pointer = if selected {
        format!("{} ", opts.glyphs.prompt)
    } else {
        "  ".to_string()
    };
    put(buf, g.rx, y, end, &pointer, theme.accent);
    let label_style = if selected {
        bold(theme.accent)
    } else {
        theme.fg
    };
    let arrow_x = g.value_x - 2;
    let label = super::catalog::entry_label(row.entry);
    put_cut(buf, g.rx + 2, y, arrow_x - 1, &label, label_style, ascii);

    if let RowState::Editing(buffer, cursor) = state {
        draw_input(buf, (g.value_x, y), end, buffer, cursor, opts);
        return;
    }
    let changed = text::changed(row.entry, config);
    let room = usize::from(end.saturating_sub(g.value_x + 2));
    let value = truncate_to_width(&text::value(row.entry, config), room, !ascii);
    let (open, close) = if ascii {
        ("< ", " >")
    } else {
        ("◂ ", " ▸")
    };
    let after = if selected {
        let value_style = bold(if changed { theme.yellow } else { theme.bold });
        put(buf, arrow_x, y, end, open, theme.faint);
        let x = put(buf, g.value_x, y, end, &value, value_style);
        put(buf, x, y, end, close, theme.faint) + 1
    } else {
        let value_style = if changed { theme.yellow } else { theme.dim };
        put(buf, g.value_x, y, end, &value, value_style) + 2
    };
    if changed {
        let note = t!("tui-settings-row-default", value = text::default(row.entry));
        put_cut(buf, after, y, end, &note, theme.faint, ascii);
    }
}

/// The text input in place of the value: the buffer, the block cursor, and a
/// window that keeps the cursor in view on a long value.
fn draw_input(
    buf: &mut Buffer,
    (x, y): (u16, u16),
    end: u16,
    buffer: &str,
    cursor: usize,
    opts: &RenderOptions,
) {
    let block = opts.theme.fg.add_modifier(Modifier::REVERSED);
    let room = usize::from(end.saturating_sub(x)).max(1);
    let start = cursor.saturating_sub(room - 1);
    let mut x = x;
    for (index, ch) in buffer.chars().enumerate().skip(start) {
        let mut utf8 = [0; 4];
        let style = if index == cursor {
            block
        } else {
            opts.theme.bold
        };
        x = put(buf, x, y, end, ch.encode_utf8(&mut utf8), style);
    }
    if cursor >= buffer.chars().count() {
        put(buf, x, y, end, " ", block);
    }
}
