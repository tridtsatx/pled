//! Painting the search overlay, cell for cell as the mockup's `mockSearch`
//! lays it out: the box centred across the screen one row from the top, the
//! query and its `N results`, the chips, a divider, the ranked rows (pointer,
//! icon, label with the matched graphemes underlined, extra, description at a
//! fixed column, category flush right), a divider, the detail line and the
//! hint row. Everything is read off [`SearchState`]; nothing is scored here.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders};
use unicode_segmentation::UnicodeSegmentation;

use pled_harness_i18n::t;
use pled_harness_render::{RenderOptions, display_width, truncate_to_width};

use super::{Category, Hit, SearchState};

/// The widest box — the mockup's 92 columns on a 120-column screen.
pub const MAX_WIDTH: u16 = 92;
/// Rows kept free above (and below) the box.
const TOP: u16 = 1;
/// Border, query, chips and divider above the list; divider, detail, hint
/// and border below it.
const CHROME: u16 = 8;
/// The description column, counted from the content's left edge, at full
/// width; narrower boxes scale it.
const DESC_COL: usize = 46;
/// Content width at [`MAX_WIDTH`]: one border and one pad cell each side.
const FULL_CONTENT: usize = MAX_WIDTH as usize - 4;
/// Below this content width the description column is dropped.
const MIN_DESC_CONTENT: usize = 48;
/// Cells kept free before the category column.
const GAP: u16 = 1;

/// How many list rows fit a screen `screen_rows` tall.
pub fn list_capacity(screen_rows: u16) -> usize {
    usize::from(screen_rows.saturating_sub(TOP * 2 + CHROME)).max(1)
}

/// The box for `rows` list rows on `screen`: centred across, [`TOP`] rows
/// down, as tall as its rows (one for the empty state) up to the screen.
pub fn area(screen: Rect, rows: usize) -> Rect {
    if screen.width == 0 || screen.height == 0 {
        return Rect::new(screen.x, screen.y, 0, 0);
    }
    let width = screen
        .width
        .saturating_sub(4)
        .clamp(screen.width.min(24), MAX_WIDTH);
    let room = screen
        .height
        .saturating_sub(TOP * 2)
        .max(screen.height.min(CHROME + 1));
    let wanted = u16::try_from(rows.max(1))
        .unwrap_or(u16::MAX)
        .saturating_add(CHROME);
    let height = wanted.min(room);
    let y = if screen.height >= height + TOP {
        screen.y + TOP
    } else {
        screen.y
    };
    Rect::new(screen.x + (screen.width - width) / 2, y, width, height)
}

pub fn draw(frame: &mut Frame, area: Rect, search: &SearchState, opts: &RenderOptions) {
    if area.width < 8 || area.height < 3 {
        return;
    }
    crate::ui::overlays::clear_panel(frame, area, opts);
    frame.render_widget(block(&t!("tui-search-title"), search.key(), opts), area);
    // Still unfolding: the frame first, the content once it fits.
    if area.height <= CHROME {
        return;
    }
    let x0 = area.x + 2;
    let right = area.right().saturating_sub(2);
    let width = usize::from(right.saturating_sub(x0));
    let buf = frame.buffer_mut();

    let cursor = query_row(buf, x0, right, area.y + 1, search, opts);
    chips_row(buf, x0, right, area.y + 2, search, opts);
    divider(buf, area, area.y + 3, opts);

    let rows = usize::from(area.height - CHROME);
    let desc_col = desc_column(width);
    let start = window_start(search, rows);
    let window = search.visible().enumerate().skip(start).take(rows);
    for (y, (i, hit)) in (area.y + 4..).zip(window) {
        list_row(buf, area, y, hit, i == search.selected(), desc_col, opts);
    }
    if search.visible_len() == 0 {
        put(
            buf,
            x0 + 2,
            area.y + 4,
            &t!("tui-search-no-matches"),
            right,
            opts.theme.dim,
        );
    }

    let bottom = area.bottom();
    divider(buf, area, bottom - 4, opts);
    if let Some(hit) = search.selected_hit() {
        let x = put(buf, x0, bottom - 3, &hit.head, right, opts.theme.accent);
        if !hit.detail.is_empty() {
            put(
                buf,
                x,
                bottom - 3,
                &format!("  {}", hit.detail),
                right,
                opts.theme.dim,
            );
        }
    }
    put(buf, x0, bottom - 2, &hint(opts), right, opts.theme.faint);
    frame.set_cursor_position(cursor);
}

/// Rounded frame, bold `title` on the left of the top edge, the key that
/// opens it (`shift shift`, or its fallback) faint on the right. Shared with
/// the `ctrl+r` history search, which wears the same box.
pub(crate) fn block(title: &str, key: Option<&str>, opts: &RenderOptions) -> Block<'static> {
    let border = opts.theme.border;
    let hline = opts.glyphs.hline;
    let block = Block::default()
        .borders(Borders::ALL)
        .border_set(crate::ui::chrome::border_set(opts))
        .border_style(border)
        .title(Line::from(vec![
            Span::styled(hline, border),
            Span::styled(" ", border),
            Span::styled(
                title.to_string(),
                opts.theme.bold.add_modifier(Modifier::BOLD),
            ),
            Span::styled(" ", border),
        ]));
    match key {
        Some(key) => block.title_top(
            Line::from(vec![
                Span::styled(" ", border),
                Span::styled(key.to_string(), opts.theme.faint),
                Span::styled(" ", border),
                Span::styled(hline, border),
            ])
            .right_aligned(),
        ),
        None => block,
    }
}

/// `❯ query` with `N results` flush right; returns the cursor cell. A query
/// longer than its room shows its tail, where the typing happens.
fn query_row(
    buf: &mut Buffer,
    x0: u16,
    right: u16,
    y: u16,
    search: &SearchState,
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

/// The chips: ` all ` then `  name n` per category with matches. The active
/// chip is ink on accent with a pad cell each side; the pad after it is the
/// next chip's first leading space, so no chip moves when Tab steps.
fn chips_row(
    buf: &mut Buffer,
    x0: u16,
    right: u16,
    y: u16,
    search: &SearchState,
    opts: &RenderOptions,
) {
    let active = opts.theme.accent_chip();
    let all = if search.category().is_none() {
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
    for category in Category::ALL {
        let n = search.count(category);
        let selected = search.category() == Some(category);
        if n == 0 && !selected {
            continue;
        }
        let name = category.localized_plural();
        let lead = if after_active { 1 } else { 2 };
        let width = lead + display_width(&name) + 1 + n.to_string().len();
        if usize::from(x) + width + usize::from(selected) > usize::from(right) {
            break;
        }
        if selected {
            x = put(buf, x + 1, y, &format!(" {name} {n} "), right, active);
            after_active = true;
        } else {
            x = put(buf, x + lead as u16, y, &name, right, opts.theme.dim);
            x = put(buf, x, y, &format!(" {n}"), right, opts.theme.faint);
            after_active = false;
        }
    }
}

/// One list row, laid out on the mockup's columns.
fn list_row(
    buf: &mut Buffer,
    area: Rect,
    y: u16,
    hit: &Hit,
    selected: bool,
    desc_col: Option<usize>,
    opts: &RenderOptions,
) {
    let theme = &opts.theme;
    let bar = theme.selected_bg;
    // A bar with a background of its own keeps every span's colour over it;
    // a REVERSED one (ANSI-16, mono) would turn each span into a block, so
    // there the whole row takes the bar style (as `overlays::selected_row`).
    let keeps = bar.bg.is_some() && !bar.add_modifier.contains(Modifier::REVERSED);
    let style = |s: Style| if selected && !keeps { bar } else { s };
    if selected {
        let inner = Rect::new(area.x + 1, y, area.width.saturating_sub(2), 1);
        buf.set_style(inner, bar);
    }
    let x0 = area.x + 2;
    let right = area.right().saturating_sub(2);
    let category = hit.target.category();

    // Category flush right; everything else stops a cell short of it.
    let cat = category.localized_name();
    let cat_x = right.saturating_sub(display_width(&cat) as u16);
    put(buf, cat_x, y, &cat, right, style(theme.faint));
    let stop = cat_x.saturating_sub(GAP);

    let pointer = if selected {
        format!("{} ", opts.glyphs.prompt)
    } else {
        "  ".to_string()
    };
    let x = put(buf, x0, y, &pointer, stop, style(theme.accent));
    let x = put(
        buf,
        x,
        y,
        &format!("{} ", category.icon(opts.glyphs.ascii)),
        stop,
        style(category.tone(theme)),
    );

    let desc_x = desc_col
        .filter(|_| !hit.desc.is_empty())
        .map(|col| x0 + col as u16);
    let extra_text = hit.extra.map(|e| {
        if e == "current" {
            t!("tui-search-current")
        } else {
            e.to_string()
        }
    });
    let extra_w = extra_text.as_deref().map_or(0, |e| display_width(e) + 2);
    let label_stop = desc_x.map_or(stop, |d| d.saturating_sub(1)).min(stop);
    let room = usize::from(label_stop.saturating_sub(x)).saturating_sub(extra_w);
    let label = truncate_to_width(&hit.label, room, true);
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
        lx = put(buf, lx, y, g, label_stop, style(tone));
    }
    if let Some(extra) = extra_text {
        put(buf, lx + 2, y, &extra, stop, style(theme.green));
    }
    if let Some(dx) = desc_x
        && dx < stop
    {
        let text = truncate_to_width(&hit.desc, usize::from(stop - dx), true);
        put(buf, dx, y, &text, stop, style(theme.dim));
    }
}

/// `├────┤` across the box at row `y`.
pub(crate) fn divider(buf: &mut Buffer, area: Rect, y: u16, opts: &RenderOptions) {
    let (left, mid, right) = if opts.glyphs.ascii {
        ("+", "-", "+")
    } else {
        ("├", "─", "┤")
    };
    let inner = usize::from(area.width.saturating_sub(2));
    let line = format!("{left}{}{right}", mid.repeat(inner));
    buf.set_stringn(area.x, y, line, usize::from(area.width), opts.theme.border);
}

fn hint(opts: &RenderOptions) -> String {
    let arrows = format!("{}{}", opts.glyphs.arrow_up, opts.glyphs.arrow_down);
    t!("tui-search-hint", arrows = arrows)
}

/// The description column for a content `width`: the mockup's column at
/// full width, scaled down with the box, dropped when the box is narrow.
fn desc_column(width: usize) -> Option<usize> {
    (width >= MIN_DESC_CONTENT).then(|| (width * DESC_COL / FULL_CONTENT).min(DESC_COL))
}

/// The first row shown: the stored scroll, pulled so the selection stays in
/// a `rows`-tall window (a resize can shrink it under the stored value).
fn window_start(search: &SearchState, rows: usize) -> usize {
    let sel = search.selected();
    let scroll = search.scroll();
    if sel < scroll {
        sel
    } else if sel >= scroll + rows {
        sel + 1 - rows
    } else {
        scroll
    }
}

/// The ink colour of `style` without its weight — the mockup's "bold" tone
/// on text drawn at normal weight.
pub(crate) fn ink(style: Style) -> Style {
    Style {
        fg: style.fg,
        ..Style::default()
    }
}

/// Write `text` from `x` without passing `stop`; returns the cell after it.
pub(crate) fn put(buf: &mut Buffer, x: u16, y: u16, text: &str, stop: u16, style: Style) -> u16 {
    if x >= stop {
        return x;
    }
    buf.set_stringn(x, y, text, usize::from(stop - x), style).0
}

/// The end of `text` that fits `width` cells.
pub(crate) fn tail_to_width(text: &str, width: usize) -> String {
    if display_width(text) <= width {
        return text.to_string();
    }
    let mut out: Vec<&str> = Vec::new();
    let mut used = 0;
    for g in text.graphemes(true).rev() {
        let w = display_width(g);
        if used + w > width {
            break;
        }
        used += w;
        out.push(g);
    }
    out.into_iter().rev().collect()
}
