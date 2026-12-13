//! The model picker's detail lines under the list and its footer: the key
//! hints, or the strip Enter opens — what to use the model for, and the
//! session's thinking level. Only facts the catalog carries are printed.

use ratatui::style::{Modifier, Style};

use pled_harness_i18n::t;
use pled_harness_render::{display_width, truncate_to_width};
use pled_harness_types::{ModelInfo, ModelKind};

use crate::binding::Action as KeyAction;
use crate::ui::model_catalog::{
    ctx_label, effort_chip, intelligence_label, model_price_detail, speed_label, strip_efforts,
};
use crate::ui::model_palette::{Pane, Row, Scope, Strip, StripRow};
use crate::ui::model_palette_roles::{self, Role};
use crate::ui::model_palette_view::{Canvas, Geo, View, glyph};

/// Between strip chips.
const CHIP_GAP: &str = "  ";

pub(crate) fn paint(c: &mut Canvas, geo: &Geo, view: &View) {
    view.details(c, geo);
    let (x, y, width) = geo.footer();
    match &view.palette.strip {
        Some(strip) => match &strip.fusion {
            Some(selectors) => view.fusion_strip(c, x, y, width, selectors),
            None => view.strip(c, x, y, width, strip),
        },
        None => view.hints(c, x, y, width),
    }
}

impl View<'_, '_> {
    fn highlighted(&self) -> Option<&ModelInfo> {
        self.selected
            .and_then(|index| self.rows.get(index))
            .and_then(Row::model)
    }

    /// Two lines under the list: the highlighted model's facts and chips, or
    /// the highlighted role's.
    fn details(&self, c: &mut Canvas, geo: &Geo) {
        let opts = self.opts;
        let sep = opts.glyphs.dot_sep;
        let width = usize::from(geo.le.saturating_sub(geo.lx));
        let (y, x) = (geo.detail, geo.lx);
        if self.locked().is_some() {
            return;
        }
        if *self.scope == Scope::Roles && self.palette.assigning.is_none() {
            let role = self.palette.selected_role();
            let role_label = role.label();
            let x = c.put(x, y, &role_label, opts.theme.bold);
            let holds =
                model_palette_roles::current(self.state, role).unwrap_or_else(|| role.unset());
            let rest = format!("{sep}{}{sep}{holds}", role.purpose());
            let room = width.saturating_sub(display_width(&role_label));
            c.put(x, y, &truncate_to_width(&rest, room, true), opts.theme.dim);
            let hint = match role {
                Role::Session => t!("tui-models-role-hint-session"),
                Role::Planner | Role::Implementer => t!("tui-models-role-hint-fusion"),
                Role::Default | Role::Compaction | Role::Title | Role::Explain => {
                    t!("tui-models-role-hint-config")
                }
            };
            c.put(
                geo.lx,
                y + 1,
                &truncate_to_width(&hint, width, true),
                opts.theme.faint,
            );
            return;
        }
        let Some(model) = self.highlighted() else {
            return;
        };
        let name = truncate_to_width(&model.display_name, width, true);
        let x = c.put(x, y, &name, opts.theme.bold.add_modifier(Modifier::BOLD));
        let room = width.saturating_sub(display_width(&name));
        let facts = model_facts(model, sep, opts.glyphs.ascii);
        c.put(x, y, &truncate_to_width(&facts, room, true), opts.theme.dim);
        self.chips(c, geo.lx, y + 1, width, model);
    }

    /// `● current · ★ favourite · zdr · compaction · recently used`.
    fn chips(&self, c: &mut Canvas, x: u16, y: u16, width: usize, model: &ModelInfo) {
        let opts = self.opts;
        let sep = opts.glyphs.dot_sep;
        let key = model.route.to_string();
        let flags = self.src.flags.get(&key).copied().unwrap_or_default();
        let mut chips: Vec<(String, Style)> = Vec::new();
        let roles = model_palette_roles::held_by(self.state, &model.route);
        if roles.contains(&Role::Session) {
            chips.push((
                format!(
                    "{} {}",
                    glyph(opts, "●", "*"),
                    t!("tui-models-chip-current")
                ),
                opts.theme.green,
            ));
        }
        if flags.favorite {
            chips.push((
                format!(
                    "{} {}",
                    glyph(opts, "★", "+"),
                    t!("tui-models-chip-favourite")
                ),
                opts.theme.yellow,
            ));
        }
        if flags.allows_zdr(model.privacy.zdr, self.src.strict_zdr) {
            chips.push(("zdr".to_string(), opts.theme.green));
        }
        if model.privacy.trains_on_data {
            chips.push((t!("tui-models-chip-trains"), opts.theme.red));
        }
        if model.privacy.limited_regions {
            chips.push((t!("tui-models-chip-limited-regions"), opts.theme.yellow));
        }
        if let Some(tier) = model.tier {
            chips.push((tier.as_str().to_string(), opts.theme.faint));
        }
        for role in roles.iter().filter(|role| **role != Role::Session) {
            chips.push((role.label(), opts.theme.cyan));
        }
        if self.src.recent.contains(&key) {
            chips.push((t!("tui-models-chip-recent"), opts.theme.faint));
        }
        let levels = strip_efforts(model);
        if !levels.is_empty() {
            let names: Vec<&str> = levels.iter().map(|e| e.as_str()).collect();
            chips.push((
                t!("tui-models-chip-thinking", levels = names.join(" ")),
                opts.theme.faint,
            ));
        }
        let mut at = x;
        let mut used = 0;
        for (index, (text, style)) in chips.iter().enumerate() {
            let text = if index == 0 {
                text.clone()
            } else {
                format!("{sep}{text}")
            };
            used += display_width(&text);
            if used > width {
                break;
            }
            at = c.put(at, y, &text, *style);
        }
    }

    /// The footer: omp's hints on the first row, Pled Harness's chords on the second.
    fn hints(&self, c: &mut Canvas, x: u16, y: u16, width: usize) {
        let opts = self.opts;
        let sep = opts.glyphs.dot_sep;
        let enter = glyph(opts, "⏎", "enter");
        let esc = glyph(opts, "⎋", "esc");
        let ud = glyph(opts, "↑/↓", "up/down");
        let kind = glyph(opts, "alt+←/→", "alt+left/right");
        let left = glyph(opts, "←", "left");
        let right = glyph(opts, "→", "right");
        let locked = self.locked().is_some();
        let first = if let Some(role) = self.palette.assigning {
            t!(
                "tui-models-hint-assigning",
                enter = enter,
                role = role.label(),
                sep = sep,
                ud = ud,
                left = left,
                kind = kind,
                esc = esc
            )
        } else if locked {
            t!(
                "tui-models-hint-locked",
                enter = enter,
                sep = sep,
                ud = ud,
                esc = esc
            )
        } else if self.palette.pane == Pane::Sidebar {
            t!(
                "tui-models-hint-sidebar",
                ud = ud,
                sep = sep,
                right = right,
                kind = kind,
                esc = esc
            )
        } else if *self.scope == Scope::Roles {
            t!(
                "tui-models-hint-roles",
                enter = enter,
                sep = sep,
                backspace = glyph(opts, "⌫", "backspace"),
                ud = ud,
                left = left,
                esc = esc
            )
        } else {
            t!(
                "tui-models-hint-list",
                enter = enter,
                sep = sep,
                ud = ud,
                left = left,
                kind = kind,
                esc = esc
            )
        };
        c.put(
            x,
            y,
            &truncate_to_width(&first, width, true),
            opts.theme.faint,
        );
        if let Some(provider) = &self.palette.confirm_logout {
            let chord = self
                .state
                .keymap
                .hint(KeyAction::ModelPickerLogout)
                .unwrap_or_default();
            let ask = t!(
                "tui-models-confirm-logout",
                key = chord,
                provider = provider
            );
            c.put(
                x,
                y + 1,
                &truncate_to_width(&ask, width, true),
                opts.theme.red.add_modifier(Modifier::BOLD),
            );
            return;
        }
        let second = truncate_to_width(&self.chord_hints().join(sep), width, true);
        c.put(x, y + 1, &second, opts.theme.faint);
    }

    /// The palette's own chords, spelled from the live keymap, where they
    /// apply to what is highlighted.
    fn chord_hints(&self) -> Vec<String> {
        let keymap = &self.state.keymap;
        let chord = |action: KeyAction, label: String| {
            keymap.hint(action).map(|chord| format!("{chord} {label}"))
        };
        let provider = match self.scope {
            Scope::Provider(id) => Some(id.as_str()),
            Scope::Roles | Scope::All | Scope::Favourites => {
                self.highlighted().map(|m| m.route.provider.as_str())
            }
        };
        let auth = provider.and_then(|id| self.src.auth_for(id));
        let on_model = self.highlighted().is_some();
        [
            on_model
                .then(|| {
                    chord(
                        KeyAction::ModelPickerFavorite,
                        t!("tui-models-chord-favourite"),
                    )
                })
                .flatten(),
            on_model
                .then(|| chord(KeyAction::ModelPickerZdr, "zdr".to_string()))
                .flatten(),
            chord(
                KeyAction::ModelPickerKind,
                t!("tui-models-chord-capabilities"),
            ),
            on_model
                .then(|| {
                    chord(
                        KeyAction::ModelPickerCompaction,
                        t!("tui-models-chord-compaction"),
                    )
                })
                .flatten(),
            auth.filter(|info| info.state == pled_harness_types::AuthState::Configured)
                .and_then(|_| {
                    chord(
                        KeyAction::ModelPickerAccount,
                        t!("tui-models-chord-account"),
                    )
                }),
            auth.filter(|info| !info.accounts.is_empty())
                .and_then(|_| chord(KeyAction::ModelPickerLogout, t!("tui-models-chord-logout"))),
            chord(
                KeyAction::ModelPickerRefresh,
                t!("tui-models-chord-refresh"),
            ),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// `use for  [this session]  default  compaction …` over
    /// `thinking  ◔ low  [◑ med]  ◒ high …   ←/→ choose · ⏎ apply · ⎋ keep`.
    fn strip(&self, c: &mut Canvas, x: u16, y: u16, width: usize, strip: &Strip) {
        let opts = self.opts;
        let sep = opts.glyphs.dot_sep;
        let theme = &opts.theme;
        let end = x + u16::try_from(width).unwrap_or(u16::MAX);
        let held = model_palette_roles::held_by(self.state, &strip.route);
        let mut at = c.put(
            x,
            y,
            &pad_label(&t!("tui-models-strip-use-for"), 10),
            theme.dim,
        );
        for (index, role) in strip.roles.iter().enumerate() {
            let mark = if held.contains(role) {
                format!("{} ", glyph(opts, "●", "*"))
            } else {
                String::new()
            };
            let label = format!(" {mark}{} ", role.label());
            if at + u16::try_from(display_width(&label)).unwrap_or(u16::MAX) > end {
                c.put(at, y, opts.glyphs.ellipsis, theme.faint);
                break;
            }
            let style = match (index == strip.role, strip.row) {
                (true, StripRow::Role) => theme.accent_chip(),
                (true, StripRow::Thinking) => theme.accent,
                (false, _) => theme.dim,
            };
            at = c.put(at, y, &label, style);
            at = c.put(at, y, CHIP_GAP, theme.dim);
        }
        let y = y + 1;
        let hint = t!(
            "tui-models-strip-hints",
            lr = glyph(opts, "←/→", "left/right"),
            sep = sep,
            ud = glyph(opts, "↑/↓", "up/down"),
            enter = glyph(opts, "⏎", "enter"),
            esc = glyph(opts, "⎋", "esc"),
        );
        let hint_x = end.saturating_sub(u16::try_from(display_width(&hint)).unwrap_or(0));
        let mut at = c.put(
            x,
            y,
            &pad_label(&t!("tui-models-strip-thinking"), 10),
            theme.dim,
        );
        if strip.efforts.is_empty() {
            c.put(at, y, &t!("tui-models-strip-not-adjustable"), theme.faint);
        } else if !strip.thinking_applies() {
            c.put(at, y, &t!("tui-models-strip-session-only"), theme.faint);
        } else {
            for effort in &strip.efforts {
                let label = format!(" {} ", effort_chip(*effort, opts.glyphs.ascii));
                if at + u16::try_from(display_width(&label)).unwrap_or(u16::MAX) + 1 > hint_x {
                    break;
                }
                let style = match (Some(*effort) == strip.effort, strip.row) {
                    (true, StripRow::Thinking) => theme.accent_chip(),
                    (true, StripRow::Role) => theme.accent,
                    (false, _) => theme.dim,
                };
                at = c.put(at, y, &label, style);
                at = c.put(at, y, " ", theme.dim);
            }
        }
        if hint_x > at {
            c.put(hint_x, y, &hint, theme.faint);
        }
    }
}

fn pad_label(text: &str, width: usize) -> String {
    let used = display_width(text);
    if used >= width {
        text.to_string()
    } else {
        format!("{text}{}", " ".repeat(width - used))
    }
}

/// ` · 1M ctx · 128k out · $5 / $25 per M · reasoning · vision · ✦ 58 · ~93t/s`:
/// what the catalog states, in omp's order.
fn model_facts(model: &ModelInfo, sep: &str, ascii: bool) -> String {
    let mut facts = Vec::new();
    if model.context_window.is_some() {
        facts.push(t!(
            "tui-models-fact-ctx",
            size = ctx_label(model.context_window)
        ));
    }
    if model.max_output.is_some() {
        facts.push(t!(
            "tui-models-fact-out",
            size = ctx_label(model.max_output)
        ));
    }
    if model.pricing.is_some() {
        facts.push(model_price_detail(model));
    }
    if model.supports_reasoning {
        facts.push(t!("tui-models-cap-reasoning"));
    }
    if model.supports_vision {
        facts.push(t!("tui-models-cap-vision"));
    }
    let intelligence = intelligence_label(model, ascii);
    if !intelligence.is_empty() {
        facts.push(intelligence);
    }
    let speed = speed_label(model);
    if !speed.is_empty() {
        facts.push(speed);
    }
    if model
        .pricing
        .is_some_and(|pricing| pricing.cache_read_per_m.is_some())
    {
        facts.push(t!("tui-models-fact-cache"));
    }
    if model.kind != ModelKind::Chat {
        facts.push(t!("tui-models-fact-kind", kind = model.kind.as_str()));
    }
    facts.iter().map(|fact| format!("{sep}{fact}")).collect()
}
