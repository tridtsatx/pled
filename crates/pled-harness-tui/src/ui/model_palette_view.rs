//! Drawing for the model picker: the full-screen box, the sidebar of scopes,
//! and the body's head — the scope line, the kind tabs, the search row. The
//! list (and the Roles and sign-in views in its place) is painted by
//! [`crate::ui::model_palette_list`]; the detail lines and the footer by
//! [`crate::ui::model_palette_detail`].
//!
//! A frame is painted into a [`Canvas`] of positioned strings first (see
//! [`crate::ui::model_palette_canvas`]), then copied into the buffer.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;

use pled_harness_i18n::t;
use pled_harness_render::{RenderOptions, display_width, truncate_to_width};

use crate::binding::Action as KeyAction;
use crate::state::{AppState, Focus, Overlay};
use crate::ui::model_catalog::{Capability, KIND_TABS};
use crate::ui::model_palette::{ModelPalette, Pane, Row, Scope, SideRow, Sources};
use crate::ui::model_palette_rows::Catalog;

pub(crate) use crate::ui::model_palette_canvas::{Canvas, glyph, on_bar};

/// The sidebar's width, from the box's left edge to its rule.
const SIDEBAR_W: u16 = 24;
/// Below this box width the sidebar is left out; ←/→ still move the focus.
const SIDEBAR_MIN_BOX: u16 = 72;
/// The smallest box that draws its content (one list row).
const MIN_BOX_H: u16 = 16;
const MIN_BOX_W: u16 = 30;
/// Footer rows under the divider: the key hints, or the strip.
pub(crate) const FOOTER_ROWS: u16 = 2;

/// Where everything sits in a box of `area`.
pub(crate) struct Geo {
    pub(crate) area: Rect,
    /// The sidebar rule's column, when the sidebar is drawn.
    pub(crate) side: Option<u16>,
    /// The body's text columns: `lx..le`. The selection bar runs one column
    /// either side.
    pub(crate) lx: u16,
    pub(crate) le: u16,
    /// The scope line, the kind tabs, the search row.
    pub(crate) head: u16,
    /// The first list row and how many there are.
    pub(crate) top: u16,
    pub(crate) list_h: usize,
    /// The two detail lines under the list.
    pub(crate) detail: u16,
    /// The divider above the footer.
    pub(crate) divider: u16,
}

impl Geo {
    fn of(area: Rect) -> Option<Self> {
        if area.width < MIN_BOX_W || area.height < MIN_BOX_H {
            return None;
        }
        let side = (area.width >= SIDEBAR_MIN_BOX).then_some(area.x + SIDEBAR_W);
        let divider = area.bottom() - 2 - FOOTER_ROWS;
        let head = area.y + 1;
        let top = head + 4;
        let detail = divider - 2;
        Some(Self {
            area,
            side,
            lx: side.map_or(area.x + 2, |sx| sx + 2),
            le: area.right() - 4,
            head,
            top,
            // List rows end one spacer above the detail lines.
            list_h: usize::from(detail.saturating_sub(1 + top)),
            detail,
            divider,
        })
    }

    /// The footer's text columns and first row.
    pub(crate) fn footer(&self) -> (u16, u16, usize) {
        let width = usize::from(self.area.width.saturating_sub(4));
        (self.area.x + 2, self.divider + 1, width)
    }
}

/// The picker as one frame draws it.
pub(crate) struct PreparedPalette {
    /// The window start for the box's full size (not the unfolding one):
    /// `prepare_frame` stores it so the next frame starts from it.
    scroll: usize,
    /// The whole screen: blanked around the box, so the 1-column margins
    /// show no stray prompt or rail glyphs.
    screen: Rect,
    canvas: Canvas,
    cursor: Option<(u16, u16)>,
}

/// The picker's box: the whole screen less a column each side.
pub(crate) fn full_area(screen: Rect) -> Rect {
    if screen.width < 3 {
        return screen;
    }
    Rect::new(screen.x + 1, screen.y, screen.width - 2, screen.height)
}

/// Build the rows once and paint the whole frame from them: the box over
/// `screen` (grown while it unfolds after `elapsed` ms), the window the list
/// scrolls to, and every cell. Nothing is kept across frames but the window.
pub(crate) fn prepare(
    state: &AppState,
    palette: &ModelPalette,
    screen: Rect,
    elapsed: Option<u64>,
    opts: &RenderOptions,
) -> (Rect, PreparedPalette) {
    let src = Sources::of(state);
    let catalog = palette.catalog(&src);
    let scope = palette.shown_scope(&catalog);
    let rows = catalog.rows(&scope);
    let selected = palette.selected_index(&rows);
    let full = full_area(screen);
    let full_h = Geo::of(full).map_or(0, |geo| geo.list_h);
    let (scroll, _) = window(palette.scroll, &rows, selected, full_h);
    let area = elapsed.map_or(full, |ms| crate::ui::popup::grow_center(full, ms));
    let mut canvas = Canvas::new(area);
    let cursor = Geo::of(area).map(|geo| {
        let side = match geo.side {
            Some(_) => catalog.sidebar(),
            None => Vec::new(),
        };
        let view = View {
            state,
            palette,
            src: &src,
            catalog: &catalog,
            scope: &scope,
            rows: &rows,
            side: &side,
            selected,
            scroll,
            opts,
        };
        view.paint(&mut canvas, &geo)
    });
    (
        area,
        PreparedPalette {
            scroll,
            screen,
            canvas,
            cursor,
        },
    )
}

/// The window over `rows` for a list of `list_h` lines: its start and how
/// many rows it shows. A list that overflows keeps its last line for the
/// `… N more` note, so the selection never sits under it.
pub(crate) fn window(
    stored: usize,
    rows: &[Row],
    selected: Option<usize>,
    list_h: usize,
) -> (usize, usize) {
    let height = if rows.len() > list_h {
        list_h.saturating_sub(1)
    } else {
        list_h
    };
    (
        ModelPalette::window_from(stored, rows, selected, height),
        height,
    )
}

/// Keep the window this frame resolved, so moving inside it next frame does
/// not shift it.
pub(crate) fn store_scroll(state: &mut AppState, prepared: &PreparedPalette) {
    if let Focus::Overlay(Overlay::ModelPalette { palette }) = &mut state.focus {
        palette.scroll = prepared.scroll;
    }
}

pub(crate) fn draw(
    frame: &mut Frame,
    area: Rect,
    prepared: &PreparedPalette,
    opts: &RenderOptions,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    frame.render_widget(ratatui::widgets::Clear, prepared.screen);
    crate::ui::overlays::clear_panel(frame, area, opts);
    prepared.canvas.draw(frame);
    if let Some(position) = prepared.cursor {
        frame.set_cursor_position(position);
    }
}

/// What one frame is painted from.
pub(crate) struct View<'v, 'a> {
    pub(crate) state: &'v AppState,
    pub(crate) palette: &'v ModelPalette,
    pub(crate) src: &'v Sources<'a>,
    pub(crate) catalog: &'v Catalog<'a>,
    /// The scope the body shows (`/login` may still be landing on one).
    pub(crate) scope: &'v Scope,
    pub(crate) rows: &'v [Row<'a>],
    pub(crate) side: &'v [SideRow],
    pub(crate) selected: Option<usize>,
    /// The stored window start for the full-size box.
    pub(crate) scroll: usize,
    pub(crate) opts: &'v RenderOptions,
}

impl View<'_, '_> {
    /// Paint the frame; returns where the terminal cursor goes (the end of
    /// the query).
    fn paint(&self, c: &mut Canvas, geo: &Geo) -> (u16, u16) {
        self.frame(c, geo);
        if let Some(sx) = geo.side {
            self.sidebar(c, geo, sx);
        }
        self.scope_line(c, geo);
        self.kind_tabs(c, geo);
        let cursor = self.search(c, geo);
        self.body(c, geo);
        crate::ui::model_palette_detail::paint(c, geo, self);
        cursor
    }

    /// Whether the scope shown is a provider that needs a sign-in.
    pub(crate) fn locked(&self) -> Option<&str> {
        match self.scope {
            Scope::Provider(id) if !self.catalog.signed_in(id) => Some(id),
            Scope::Provider(_) | Scope::Roles | Scope::All | Scope::Favourites => None,
        }
    }

    /// Border, title, the opening chord, the sidebar rule and the divider.
    fn frame(&self, c: &mut Canvas, geo: &Geo) {
        let opts = self.opts;
        let (area, border) = (geo.area, opts.theme.border);
        let set = crate::ui::chrome::border_set(opts);
        let inner = usize::from(area.width - 2);
        let hline = set.horizontal_top;
        c.put(
            area.x,
            area.y,
            &format!("{}{}{}", set.top_left, hline.repeat(inner), set.top_right),
            border,
        );
        let bottom = area.bottom() - 1;
        c.put(
            area.x,
            bottom,
            &format!(
                "{}{}{}",
                set.bottom_left,
                set.horizontal_bottom.repeat(inner),
                set.bottom_right
            ),
            border,
        );
        for y in area.y + 1..bottom {
            c.put(area.x, y, set.vertical_left, border);
            c.put(area.right() - 1, y, set.vertical_right, border);
        }
        c.put(
            area.x,
            geo.divider,
            &format!(
                "{}{}{}",
                glyph(opts, "├", "+"),
                hline.repeat(inner),
                glyph(opts, "┤", "+")
            ),
            border,
        );
        if let Some(sx) = geo.side {
            c.put(sx, area.y, glyph(opts, "┬", "+"), border);
            c.put(sx, geo.divider, glyph(opts, "┴", "+"), border);
            for y in area.y + 1..geo.divider {
                c.put(sx, y, set.vertical_left, border);
            }
        }
        let x = c.put(area.x + 2, area.y, " ", border);
        let x = c.put(x, area.y, &t!("tui-models-title"), opts.theme.bold);
        let x = c.put(x, area.y, &self.title_suffix(), opts.theme.dim);
        c.put(x, area.y, " ", border);
        let chord = self
            .state
            .keymap
            .hint(KeyAction::ModelPicker)
            .unwrap_or_else(|| "/model".to_string());
        let end = area.right() - 3;
        let x = c.rput(end, area.y, &chord, opts.theme.faint);
        c.put(x.saturating_sub(1), area.y, " ", border);
        c.put(end, area.y, " ", border);
    }

    /// The filters in force and the list's cache health, after the title.
    fn title_suffix(&self) -> String {
        let palette = self.palette;
        let sep = self.opts.glyphs.dot_sep;
        let mut parts = Vec::new();
        if palette.for_zdr {
            parts.push(t!("tui-models-title-pick-zdr"));
        } else if palette.zdr_only || self.src.zdr_only {
            parts.push(t!("tui-models-title-zdr-only"));
        }
        match palette.capability {
            Capability::All => {}
            Capability::Reasoning => parts.push(t!("tui-models-cap-reasoning")),
            Capability::Vision => parts.push(t!("tui-models-cap-vision")),
        }
        let suffix: String = parts.iter().map(|part| format!("{sep}{part}")).collect();
        crate::ui::overlays::title_with_badge(
            &suffix,
            self.state.lists.badge(crate::cache::ListKind::Models),
        )
    }

    fn sidebar(&self, c: &mut Canvas, geo: &Geo, sx: u16) {
        let opts = self.opts;
        let x = geo.area.x + 2;
        let top = geo.head;
        let height = usize::from(geo.divider - top);
        let focused = self.palette.pane == Pane::Sidebar;
        // ponytail: scrolls only to keep the active entry on screen; a
        // sidebar taller than the box shows its tail when that one is low.
        let active = self
            .side
            .iter()
            .position(|row| matches!(row, SideRow::Entry(e) if e.scope == *self.scope))
            .unwrap_or(0);
        let start = (active + 1).saturating_sub(height);
        for (offset, row) in self.side.iter().skip(start).take(height).enumerate() {
            let y = top + offset as u16;
            let entry = match row {
                SideRow::Separator => {
                    let w = usize::from(sx.saturating_sub(x + 1));
                    c.put(x, y, &opts.glyphs.hline.repeat(w), opts.theme.faint);
                    continue;
                }
                SideRow::Entry(entry) => entry,
            };
            let is_active = entry.scope == *self.scope;
            // The active entry carries the bar while the sidebar has focus,
            // an accent label alone while the list has it.
            let bar = is_active && focused;
            if bar {
                c.fill(Rect::new(x - 1, y, sx - x + 1, 1), opts.theme.selected_bg);
            }
            let (icon, icon_style) = match &entry.scope {
                Scope::Roles => (glyph(opts, "◆", "*"), opts.theme.accent),
                Scope::All => (glyph(opts, "≡", "="), opts.theme.accent),
                Scope::Favourites => (glyph(opts, "★", "+"), opts.theme.yellow),
                Scope::Provider(_) if entry.signed_in && !entry.empty => {
                    (glyph(opts, "●", "*"), opts.theme.green)
                }
                Scope::Provider(_) => (glyph(opts, "○", "o"), opts.theme.faint),
            };
            let muted = !entry.signed_in || entry.empty;
            let label_style = if is_active {
                opts.theme.accent.add_modifier(Modifier::BOLD)
            } else if muted {
                opts.theme.faint
            } else {
                opts.theme.fg
            };
            let lx = c.put(x, y, icon, on_bar(icon_style, bar, opts)) + 1;
            let room = usize::from(sx.saturating_sub(lx + 2))
                .saturating_sub(display_width(&entry.annotation));
            c.put(
                lx,
                y,
                &truncate_to_width(&entry.label, room, true),
                on_bar(label_style, bar, opts),
            );
            c.rput(
                sx - 1,
                y,
                &entry.annotation,
                on_bar(opts.theme.faint, bar, opts),
            );
        }
    }

    /// `bubna · 56 models`, or what the body is doing instead (assigning a
    /// role, a sign-in in progress).
    fn scope_line(&self, c: &mut Canvas, geo: &Geo) {
        let opts = self.opts;
        let sep = opts.glyphs.dot_sep;
        let width = usize::from(geo.le.saturating_sub(geo.lx));
        let (text, style) = if let Some(role) = self.palette.assigning {
            (
                t!(
                    "tui-models-assigning",
                    role = role.label(),
                    sep = sep,
                    enter = glyph(opts, "⏎", "enter"),
                    esc = glyph(opts, "⎋", "esc")
                ),
                opts.theme.accent,
            )
        } else {
            let models = |n: usize| t!("tui-models-count", count = n);
            let text = match self.scope {
                Scope::Roles => t!(
                    "tui-models-scope-roles-desc",
                    sep = sep,
                    enter = glyph(opts, "⏎", "enter")
                ),
                Scope::All => format!(
                    "{}{sep}{}",
                    t!("tui-models-scope-all"),
                    models(self.catalog.count(self.scope))
                ),
                Scope::Favourites => format!(
                    "{}{sep}{}",
                    t!("tui-models-scope-favourites"),
                    models(self.catalog.count(self.scope))
                ),
                Scope::Provider(id) => {
                    let name = self
                        .src
                        .auth_for(id)
                        .map_or(id.as_str(), |info| info.display_name.as_str());
                    match self.locked() {
                        Some(_) => format!("{name}{sep}{}", t!("tui-models-needs-signin")),
                        None => format!("{name}{sep}{}", models(self.catalog.count(self.scope))),
                    }
                }
            };
            (text, opts.theme.dim)
        };
        c.put(
            geo.lx,
            geo.head,
            &truncate_to_width(&text, width, true),
            style,
        );
    }

    /// `Kind:  all  chat  image …  alt+←/→`: the active tab on the accent.
    fn kind_tabs(&self, c: &mut Canvas, geo: &Geo) {
        let opts = self.opts;
        let y = geo.head + 1;
        let hint = glyph(opts, "alt+←/→", "alt+left/right");
        let end = c.rput(geo.le, y, hint, opts.theme.faint);
        let mut x = c.put(
            geo.lx,
            y,
            &format!("{} ", t!("tui-models-kind-label")),
            opts.theme.dim,
        );
        for tab in KIND_TABS {
            let label = format!(" {} ", localized_kind_label(tab));
            if x + u16::try_from(display_width(&label)).unwrap_or(u16::MAX) + 1 >= end {
                c.put(x, y, opts.glyphs.ellipsis, opts.theme.faint);
                break;
            }
            let style = if tab == self.palette.kind {
                opts.theme.accent_chip()
            } else {
                opts.theme.dim
            };
            x = c.put(x, y, &label, style);
        }
    }

    /// `⌕ query`, or the placeholder.
    fn search(&self, c: &mut Canvas, geo: &Geo) -> (u16, u16) {
        let opts = self.opts;
        let y = geo.head + 2;
        let x = c.put(geo.lx, y, glyph(opts, "⌕ ", "> "), opts.theme.dim);
        let room = usize::from(geo.le.saturating_sub(x + 1));
        let query = truncate_to_width(&self.palette.query, room, false);
        if query.is_empty() {
            c.put(
                x,
                y,
                &t!("tui-models-search-placeholder"),
                opts.theme.faint.add_modifier(Modifier::ITALIC),
            );
        } else {
            c.put(x, y, &query, opts.theme.fg);
        }
        (x + u16::try_from(display_width(&query)).unwrap_or(0), y)
    }
}

fn localized_kind_label(kind: Option<pled_harness_types::ModelKind>) -> String {
    match kind {
        None => t!("tui-models-kind-all"),
        Some(pled_harness_types::ModelKind::Chat) => t!("tui-models-kind-chat"),
        Some(pled_harness_types::ModelKind::Image) => t!("tui-models-kind-image"),
        Some(pled_harness_types::ModelKind::Tts) => t!("tui-models-kind-tts"),
        Some(pled_harness_types::ModelKind::Stt) => t!("tui-models-kind-stt"),
        Some(pled_harness_types::ModelKind::Embedding) => t!("tui-models-kind-embedding"),
        Some(pled_harness_types::ModelKind::Rerank) => t!("tui-models-kind-rerank"),
        Some(pled_harness_types::ModelKind::Video) => t!("tui-models-kind-video"),
        Some(pled_harness_types::ModelKind::Other) => t!("tui-models-kind-other"),
    }
}

#[cfg(test)]
#[path = "model_palette_view_tests.rs"]
mod model_palette_view_tests;
