//! The model picker's body under the search row: the list with its marks and
//! right-hand columns (intelligence, speed, window, price — omp's order), the
//! `… N more` note and the scrollbar; in its place, the Roles view and the
//! sign-in view of a provider that needs one.

use ratatui::layout::Rect;
use ratatui::style::Modifier;

use pled_harness_i18n::t;
use pled_harness_render::{RenderOptions, display_width, truncate_to_width};
use pled_harness_types::ModelInfo;

use crate::binding::Action as KeyAction;
use crate::ui::model_catalog::{
    ctx_label, intelligence_label, model_price_label, overflows, speed_label,
};
use crate::ui::model_palette::{Pane, Row, Scope};
use crate::ui::model_palette_roles::{self, Role};
use crate::ui::model_palette_view::{Canvas, Geo, View, glyph, on_bar, window};

/// Gap between right-hand columns.
const GAP: u16 = 2;
/// The narrowest name column before the optional columns are dropped.
const MIN_NAME: u16 = 24;
/// Catalog models a sign-in view previews.
const PREVIEW: usize = 12;

impl View<'_, '_> {
    pub(crate) fn body(&self, c: &mut Canvas, geo: &Geo) {
        if let Some(provider) = self.locked() {
            self.sign_in_view(c, geo, provider);
        } else if *self.scope == Scope::Roles && self.palette.assigning.is_none() {
            self.roles_view(c, geo);
        } else {
            self.list(c, geo);
        }
    }

    fn list(&self, c: &mut Canvas, geo: &Geo) {
        let opts = self.opts;
        let rows = self.rows;
        if rows.is_empty() {
            self.empty(c, geo);
            return;
        }
        let (start, height) = window(self.scroll, rows, self.selected, geo.list_h);
        let shown = &rows[start..(start + height).min(rows.len())];
        let columns = Columns::fit(geo.lx, geo.le, shown, opts);
        let current_route = self.state.picker_model();
        let current = current_route.as_ref();
        let context = self.state.rail.usage.context_tokens;
        let focused = self.palette.pane == Pane::List;
        for (offset, row) in shown.iter().enumerate() {
            let y = geo.top + offset as u16;
            let index = start + offset;
            let selected = self.selected == Some(index);
            let Row::Model {
                model, qualified, ..
            } = row
            else {
                let w = usize::from(geo.le.saturating_sub(geo.lx + 2));
                c.put(
                    geo.lx + 2,
                    y,
                    &opts.glyphs.hline.repeat(w),
                    opts.theme.faint,
                );
                continue;
            };
            // The bar marks the selection while the list has the focus; with
            // the sidebar focused the row keeps only its accent name.
            let bar = selected && focused;
            if bar {
                c.fill(
                    Rect::new(geo.lx - 1, y, geo.le - geo.lx + 2, 1),
                    opts.theme.selected_bg,
                );
            }
            let marks = Marks {
                selected,
                bar,
                qualified: *qualified,
                current: current == Some(&model.route),
                favourite: self
                    .src
                    .flags
                    .get(&model.route.to_string())
                    .is_some_and(|flags| flags.favorite),
                overflow: overflows(model, context),
            };
            model_row(c, geo, &columns, y, model, &marks, opts);
        }
        let below = &rows[(start + height).min(rows.len())..];
        let more = below.iter().filter(|row| row.selectable()).count();
        if !below.is_empty() {
            let y = geo.top + height as u16;
            let note = match more {
                0 => format!("{} {}", opts.glyphs.ellipsis, t!("tui-models-more-plain")),
                n => format!(
                    "{} {}",
                    opts.glyphs.ellipsis,
                    t!("tui-models-more-count", count = n)
                ),
            };
            c.put(geo.lx + 2, y, &note, opts.theme.faint);
        }
        self.scrollbar(c, geo, start, height);
    }

    /// The thumb (`┃` dim) over the track (`│` faint) in the box's last
    /// inner column, only while the list overflows.
    fn scrollbar(&self, c: &mut Canvas, geo: &Geo, start: usize, height: usize) {
        let total = self.rows.len();
        if total <= height {
            return;
        }
        let opts = self.opts;
        let x = geo.area.right() - 2;
        let track = geo.list_h;
        let thumb = (track * height).div_ceil(total).clamp(1, track);
        let at = (track - thumb) * start / (total - height).max(1);
        for i in 0..track {
            let (ch, style) = if (at..at + thumb).contains(&i) {
                (glyph(opts, "┃", "#"), opts.theme.dim)
            } else {
                (glyph(opts, "│", "|"), opts.theme.faint)
            };
            c.put(x, geo.top + i as u16, ch, style);
        }
    }

    /// One row per role: what holds it now, or what stands in.
    fn roles_view(&self, c: &mut Canvas, geo: &Geo) {
        let opts = self.opts;
        let focused = self.palette.pane == Pane::List;
        let label_w = Role::ALL
            .iter()
            .map(|role| display_width(&role.label()))
            .max()
            .unwrap_or(0);
        for (offset, role) in Role::ALL.iter().enumerate().take(geo.list_h) {
            let y = geo.top + offset as u16;
            let selected = offset == self.palette.role_cursor.min(Role::ALL.len() - 1);
            let bar = selected && focused;
            if bar {
                c.fill(
                    Rect::new(geo.lx - 1, y, geo.le - geo.lx + 2, 1),
                    opts.theme.selected_bg,
                );
            }
            let pointer = if bar {
                format!("{} ", glyph(opts, "❯", ">"))
            } else {
                "  ".to_string()
            };
            let mut x = c.put(geo.lx, y, &pointer, on_bar(opts.theme.accent, bar, opts));
            let held = model_palette_roles::current(self.state, *role);
            let (dot, dot_style) = match held {
                Some(_) => (glyph(opts, "●", "*"), opts.theme.green),
                None => (glyph(opts, "○", "o"), opts.theme.faint),
            };
            x = c.put(x, y, dot, on_bar(dot_style, bar, opts)) + 1;
            let label = format!("{:label_w$}", role.label());
            let label_style = if selected {
                opts.theme.accent.add_modifier(Modifier::BOLD)
            } else {
                opts.theme.fg
            };
            x = c.put(x, y, &label, on_bar(label_style, bar, opts)) + 2;
            let purpose = role.purpose();
            let purpose_w = u16::try_from(display_width(&purpose)).unwrap_or(0);
            let room = usize::from(geo.le.saturating_sub(x + purpose_w + 2));
            let value_end = match &held {
                Some(route) => {
                    let (provider, id) = route.split_once('/').unwrap_or(("", route));
                    let head = format!("{provider}/");
                    let shown = truncate_to_width(&format!("{head}{id}"), room, true);
                    let (head, name) = split_at_width(&shown, display_width(&head));
                    let x = c.put(x, y, &head, on_bar(opts.theme.faint, bar, opts));
                    c.put(x, y, &name, on_bar(opts.theme.fg, bar, opts))
                }
                None => {
                    let text = format!("{} {}", opts.glyphs.arrow_right, role.unset());
                    c.put(
                        x,
                        y,
                        &truncate_to_width(&text, room, true),
                        on_bar(opts.theme.faint, bar, opts),
                    )
                }
            };
            if *role == Role::Session
                && let Some(meta) = &self.state.meta
            {
                let effort = crate::ui::model_catalog::effort_chip(meta.effort, opts.glyphs.ascii);
                c.put(value_end + 2, y, effort, on_bar(opts.theme.dim, bar, opts));
            }
            c.rput(geo.le, y, &purpose, on_bar(opts.theme.faint, bar, opts));
        }
    }

    /// A provider that needs a sign-in: how, Enter to start it (and its
    /// progress), and what its catalog would list.
    fn sign_in_view(&self, c: &mut Canvas, geo: &Geo, provider: &str) {
        let opts = self.opts;
        let sep = opts.glyphs.dot_sep;
        let auth = self.src.auth_for(provider);
        let name = auth.map_or(provider, |info| info.display_name.as_str());
        let width = usize::from(geo.le.saturating_sub(geo.lx));
        let mut y = geo.top;
        let how = auth.map_or(String::new(), |info| {
            format!("{sep}{}", kind_label(&info.auth_kind))
        });
        c.put(
            geo.lx,
            y,
            &truncate_to_width(
                &format!(
                    "{}{how}",
                    t!("tui-models-provider-needs-signin", name = name)
                ),
                width,
                true,
            ),
            opts.theme.yellow,
        );
        y += 1;
        if let Some(detail) = auth
            .map(|info| info.detail.as_str())
            .filter(|d| !d.is_empty())
        {
            c.put(
                geo.lx,
                y,
                &truncate_to_width(detail, width, true),
                opts.theme.dim,
            );
            y += 1;
        }
        y += 1;
        let login = self
            .palette
            .login
            .as_ref()
            .filter(|login| login.provider == provider);
        let (line, style) = match login {
            Some(login) if login.failed => (format!("! {}", login.text), opts.theme.red),
            Some(login) => (
                format!("{} {}", opts.glyphs.running, login.text),
                opts.theme.yellow,
            ),
            None => (
                format!(
                    "{} {} {}",
                    glyph(opts, "❯", ">"),
                    glyph(opts, "⏎", "enter"),
                    t!("tui-models-action-signin")
                ),
                opts.theme.accent,
            ),
        };
        c.put(geo.lx, y, &truncate_to_width(&line, width, true), style);
        y += 2;
        let catalog: Vec<&ModelInfo> = self
            .src
            .models
            .iter()
            .filter(|m| m.route.provider == provider)
            .collect();
        if catalog.is_empty() {
            return;
        }
        c.put(
            geo.lx,
            y,
            &t!("tui-models-catalog-count", count = catalog.len()),
            opts.theme.faint,
        );
        for model in catalog.iter().take(PREVIEW) {
            y += 1;
            if y >= geo.detail {
                break;
            }
            let id = truncate_to_width(&model.route.model, width.saturating_sub(2), true);
            c.put(geo.lx + 2, y, &id, opts.theme.faint);
        }
    }

    /// What an empty list says.
    fn empty(&self, c: &mut Canvas, geo: &Geo) {
        let opts = self.opts;
        let (x, y) = (geo.lx + 2, geo.top);
        // A catalog that did not arrive says so, instead of passing for "no
        // matches" (or loading forever after a failure).
        if self.state.models.is_empty() {
            match crate::cache::list_pane(0, 0, &self.state.lists.models) {
                crate::cache::ListPane::Failed { reason } => {
                    let reason = truncate_to_width(
                        &reason,
                        usize::from(geo.le.saturating_sub(geo.lx)),
                        true,
                    );
                    c.put(x, y, &t!("tui-models-load-failed"), opts.theme.dim);
                    c.put(x, y + 1, &reason, opts.theme.faint);
                    c.put(x, y + 2, &t!("tui-models-retry"), opts.theme.faint);
                    return;
                }
                crate::cache::ListPane::Loading => {
                    c.put(
                        x,
                        y,
                        &format!("{}{}", t!("tui-models-loading"), opts.glyphs.ellipsis),
                        opts.theme.faint,
                    );
                    return;
                }
                crate::cache::ListPane::Rows
                | crate::cache::ListPane::NoMatch
                | crate::cache::ListPane::Empty => {}
            }
        }
        if !self.palette.query.trim().is_empty() {
            c.put(x, y, &t!("tui-models-no-matches"), opts.theme.dim);
            c.put(x, y + 1, &t!("tui-models-widen-search"), opts.theme.faint);
            return;
        }
        let text = match self.scope {
            Scope::Favourites => {
                let chord = self
                    .state
                    .keymap
                    .hint(KeyAction::ModelPickerFavorite)
                    .unwrap_or_default();
                t!(
                    "tui-models-no-favourites",
                    sep = opts.glyphs.dot_sep,
                    key = chord
                )
            }
            Scope::Roles | Scope::All | Scope::Provider(_) => t!("tui-models-nothing-filtered"),
        };
        c.put(x, y, &text, opts.theme.faint);
    }
}

/// How a provider signs in, as its sign-in view says it.
fn kind_label(auth_kind: &str) -> String {
    match auth_kind {
        "oauth" => "oauth".to_string(),
        "api_key" => t!("tui-models-auth-api-key"),
        "local" => t!("tui-models-auth-local"),
        "external_cli" => "cli".to_string(),
        _ => t!("tui-models-auth-signin"),
    }
}

/// The right-hand columns that fit, and how wide each is for the rows on
/// screen. Intelligence and speed collapse when no row shown has them; the
/// window and the price always show (`—` when unknown).
struct Columns {
    intelligence: u16,
    speed: u16,
    ctx: u16,
    price: u16,
    /// Where the name and its marks must end.
    name_end: u16,
}

impl Columns {
    fn fit(lx: u16, le: u16, rows: &[Row], opts: &RenderOptions) -> Self {
        let widest = |label: &dyn Fn(&ModelInfo) -> String| -> u16 {
            rows.iter()
                .filter_map(Row::model)
                .map(|model| u16::try_from(display_width(&label(model))).unwrap_or(0))
                .max()
                .unwrap_or(0)
        };
        let ascii = opts.glyphs.ascii;
        let mut columns = Self {
            intelligence: widest(&|m| intelligence_label(m, ascii)),
            speed: widest(&speed_label),
            ctx: widest(&|m| ctx_cell(m, opts)),
            price: widest(&model_price_label),
            name_end: le,
        };
        let width = le.saturating_sub(lx);
        let total = |c: &Self| {
            [c.intelligence, c.speed, c.ctx, c.price]
                .iter()
                .filter(|w| **w > 0)
                .map(|w| w + GAP)
                .sum::<u16>()
        };
        // Drop optional columns, speed first, until the name has room.
        for drop in [0, 1, 2] {
            if width >= total(&columns) + MIN_NAME {
                break;
            }
            match drop {
                0 => columns.speed = 0,
                1 => columns.intelligence = 0,
                _ => columns.price = 0,
            }
        }
        columns.name_end = le.saturating_sub(total(&columns));
        columns
    }
}

/// `1M ◫`, `— ◫` when the window is unknown.
fn ctx_cell(model: &ModelInfo, opts: &RenderOptions) -> String {
    format!(
        "{} {}",
        ctx_label(model.context_window),
        glyph(opts, "◫", "#")
    )
}

struct Marks {
    selected: bool,
    /// Drawn on the selection bar.
    bar: bool,
    qualified: bool,
    current: bool,
    favourite: bool,
    overflow: bool,
}

/// `❯ provider/name ● ★ ⦸ context > 200k` then the columns.
fn model_row(
    c: &mut Canvas,
    geo: &Geo,
    columns: &Columns,
    y: u16,
    model: &ModelInfo,
    marks: &Marks,
    opts: &RenderOptions,
) {
    let (sel, bar) = (marks.selected, marks.bar);
    let pointer = if bar {
        format!("{} ", glyph(opts, "❯", ">"))
    } else {
        "  ".to_string()
    };
    let mut x = c.put(geo.lx, y, &pointer, on_bar(opts.theme.accent, bar, opts));
    let tail = 2 * usize::from(marks.current) + 2 * usize::from(marks.favourite);
    let room = usize::from(columns.name_end.saturating_sub(x + 1)).saturating_sub(tail);
    let prefix = if marks.qualified {
        format!("{}/", model.route.provider)
    } else {
        String::new()
    };
    let full = format!("{prefix}{}", model.route.model);
    let shown = truncate_to_width(&full, room, true);
    let prefix_w = display_width(&prefix).min(display_width(&shown));
    let (head, name) = split_at_width(&shown, prefix_w);
    x = c.put(x, y, &head, on_bar(opts.theme.faint, bar, opts));
    let name_style = if sel {
        opts.theme.accent.add_modifier(Modifier::BOLD)
    } else if marks.overflow {
        opts.theme.faint
    } else {
        opts.theme.fg
    };
    x = c.put(x, y, &name, on_bar(name_style, bar, opts));
    if marks.current {
        x = c.put(
            x + 1,
            y,
            glyph(opts, "●", "*"),
            on_bar(opts.theme.green, bar, opts),
        );
    }
    if marks.favourite {
        x = c.put(
            x + 1,
            y,
            glyph(opts, "★", "+"),
            on_bar(opts.theme.yellow, bar, opts),
        );
    }
    if marks.overflow {
        let note = format!(
            "{} {}",
            glyph(opts, "⦸", "!"),
            t!(
                "tui-models-context-overflow",
                window = ctx_label(model.context_window)
            )
        );
        if usize::from(x + 2) + display_width(&note) < usize::from(columns.name_end) {
            c.put(x + 2, y, &note, on_bar(opts.theme.red, bar, opts));
        }
    }
    let tone = on_bar(
        if marks.overflow {
            opts.theme.faint
        } else {
            opts.theme.dim
        },
        bar,
        opts,
    );
    let mut end = geo.le;
    let cells = [
        (columns.price, model_price_label(model)),
        (columns.ctx, ctx_cell(model, opts)),
        (columns.speed, speed_label(model)),
        (
            columns.intelligence,
            intelligence_label(model, opts.glyphs.ascii),
        ),
    ];
    for (width, text) in cells {
        if width == 0 {
            continue;
        }
        c.rput(end, y, &text, tone);
        end = end.saturating_sub(width + GAP);
    }
}

/// `text` split after its first `width` columns.
fn split_at_width(text: &str, width: usize) -> (String, String) {
    let mut used = 0;
    for (at, ch) in text.char_indices() {
        if used >= width {
            return (text[..at].to_string(), text[at..].to_string());
        }
        used += display_width(ch.encode_utf8(&mut [0; 4]));
    }
    (text.to_string(), String::new())
}
