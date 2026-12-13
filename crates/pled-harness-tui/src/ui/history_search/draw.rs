//! Painting the history search in the Shift Shift search's box (same
//! geometry — `search::area` / `search::list_capacity` — border, query row
//! with `N results`, chips, dividers, detail and hint rows). Rows: pointer,
//! kind icon, the one-line entry with matched graphemes underlined, the kind
//! flush right. Everything is read off [`HistorySearch`].

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use unicode_segmentation::UnicodeSegmentation;

use pled_harness_i18n::t;
use pled_harness_render::{RenderOptions, display_width, truncate_to_width};

use super::{HistoryHit, HistorySearch, Kind};
use crate::ui::search::{block, divider, ink, put, tail_to_width};

/// Border, query, chips and divider above the list; divider, detail, hint
/// and border below it — the search box's chrome.
const CHROME: u16 = 8;

pub fn draw(frame: &mut Frame, area: Rect, search: &HistorySearch, opts: &RenderOptions) {
    if area.width < 8 || area.height < 3 {
        return;
    }
    crate::ui::overlays::clear_panel(frame, area, opts);
    frame.render_widget(block(&t!("tui-history-title"), search.key(), opts), area);
    // Still unfolding: the frame first, the content once it fits.
    if area.height <= CHROME {
        return;
    }
    let x0 = area.x + 2;
    let right = area.right().saturating_sub(2);
    let buf = frame.buffer_mut();

    let cursor = query_row(buf, x0, right, area.y + 1, search, opts);
    chips_row(buf, x0, right, area.y + 2, search, opts);
    divider(buf, area, area.y + 3, opts);

    let rows = usize::from(area.height - CHROME);
    let sel = search.selected();
    let start = if sel >= search.scroll() + rows {
        sel + 1 - rows
    } else {
        search.scroll().min(sel)
    };
    let window = search.visible().enumerate().skip(start).take(rows);
    for (y, (i, hit)) in (area.y + 4..).zip(window) {
        list_row(buf, area, y, hit, i == sel, opts);
    }
    if search.visible_len() == 0 {
        let empty = if search.has_history() {
            t!("tui-history-no-matches")
        } else {
            t!("tui-history-empty")
        };
        put(buf, x0 + 2, area.y + 4, &empty, right, opts.theme.dim);
    }

    let bottom = area.bottom();
    divider(buf, area, bottom - 4, opts);
    if let Some(hit) = search.selected_hit() {
        let x = put(
            buf,
            x0,
            bottom - 3,
            &hit.kind.localized_name(),
            right,
            opts.theme.accent,
        );
        let detail = format!("  {}", t!("tui-history-detail", count = hit.lines));
        put(buf, x, bottom - 3, &detail, right, opts.theme.dim);
    }
    put(
        buf,
        x0,
        bottom - 2,
        &hint(search.key(), opts),
        right,
        opts.theme.faint,
    );
    frame.set_cursor_position(cursor);
}

/// `❯ query` with `N results` flush right; returns the cursor cell.
fn query_row(
    buf: &mut Buffer,
    x0: u16,
    right: u16,
    y: u16,
    search: &HistorySearch,
    opts: &RenderOptions,
) -> (u16, u16) {
    let n = search.total();
    let count = t!("tui-search-results", count = n);
    let count_x = right.saturating_sub(display_width(&count) as u16);
    put(buf, count_x, y, &count, right, opts.theme.faint);
    let x = put(
        buf,
        x0,
        y,
        &format!("{} ", opts.glyphs.prompt),
        right,
        opts.theme.accent,
    );
    let room = usize::from(count_x.saturating_sub(x).saturating_sub(2));
    let query = tail_to_width(search.query(), room);
    let end = put(buf, x, y, &query, count_x, ink(opts.theme.bold));
    (end.min(right), y)
}

/// ` all ` then `  prompts n` / `  bash n`, the active chip ink on accent.
fn chips_row(
    buf: &mut Buffer,
    x0: u16,
    right: u16,
    y: u16,
    search: &HistorySearch,
    opts: &RenderOptions,
) {
    let active = opts.theme.accent_chip();
    let all = if search.kind().is_none() {
        active
    } else {
        opts.theme.dim
    };
    let mut x = put(
        buf,
        x0,
        y,
        &format!(" {} ", t!("tui-search-chip-all")),
        right,
        all,
    );
    let mut after_active = false;
    for kind in Kind::ALL {
        let n = search.count(kind);
        let selected = search.kind() == Some(kind);
        if n == 0 && !selected {
            continue;
        }
        let plural = kind.localized_plural();
        let lead = if after_active { 1 } else { 2 };
        if selected {
            x = put(buf, x + 1, y, &format!(" {plural} {n} "), right, active);
            after_active = true;
        } else {
            x = put(buf, x + lead, y, &plural, right, opts.theme.dim);
            x = put(buf, x, y, &format!(" {n}"), right, opts.theme.faint);
            after_active = false;
        }
    }
}

fn list_row(
    buf: &mut Buffer,
    area: Rect,
    y: u16,
    hit: &HistoryHit,
    selected: bool,
    opts: &RenderOptions,
) {
    let theme = &opts.theme;
    let bar = theme.selected_bg;
    // As the search: a REVERSED bar (ANSI-16, mono) takes the whole row.
    let keeps = bar.bg.is_some() && !bar.add_modifier.contains(Modifier::REVERSED);
    let style = |s: Style| if selected && !keeps { bar } else { s };
    if selected {
        buf.set_style(
            Rect::new(area.x + 1, y, area.width.saturating_sub(2), 1),
            bar,
        );
    }
    let x0 = area.x + 2;
    let right = area.right().saturating_sub(2);

    let name = hit.kind.localized_name();
    let kind_x = right.saturating_sub(display_width(&name) as u16);
    put(buf, kind_x, y, &name, right, style(theme.faint));
    let stop = kind_x.saturating_sub(1);

    let pointer = if selected {
        format!("{} ", opts.glyphs.prompt)
    } else {
        "  ".to_string()
    };
    let x = put(buf, x0, y, &pointer, stop, style(theme.accent));
    let (icon, tone) = match (hit.kind, opts.glyphs.ascii) {
        (Kind::Prompt, false) => ("▸ ", theme.violet),
        (Kind::Prompt, true) => ("> ", theme.violet),
        (Kind::Bash, _) => ("$ ", theme.yellow),
    };
    let x = put(buf, x, y, icon, stop, style(tone));

    let label = truncate_to_width(&hit.label, usize::from(stop.saturating_sub(x)), true);
    // A cut label ends in `…`, which stands for the rest: no match marks it.
    let shown = label.graphemes(true).count();
    let kept = if label != hit.label {
        shown.saturating_sub(1)
    } else {
        shown
    };
    let base = if selected { ink(theme.bold) } else { theme.fg };
    let mark = theme
        .accent
        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
    let mut lx = x;
    for (i, g) in label.graphemes(true).enumerate() {
        let tone = if i < kept && hit.highlights.contains(&i) {
            mark
        } else {
            base
        };
        lx = put(buf, lx, y, g, stop, style(tone));
    }
}

/// The key that opened it steps to older entries, as in readline.
fn hint(key: Option<&str>, opts: &RenderOptions) -> String {
    let arrows = format!("{}{}", opts.glyphs.arrow_up, opts.glyphs.arrow_down);
    match key {
        Some(k) => t!("tui-history-hint-with-key", arrows = arrows, key = k),
        None => t!("tui-history-hint", arrows = arrows),
    }
}
