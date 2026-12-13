//! The model picker, laid out like oh-my-pi's model hub: a sidebar of scopes
//! (Roles, All models, Favourites, the signed-in providers, then the ones that
//! need a sign-in) beside the active scope's list. `/model`, `/login`, the hub
//! and the model chord open it.
//!
//! ```text
//! ╭─ Models ─────────────┬────────────────────────────────────────── alt+p ─╮
//! │ ◆ Roles          1/7 │ bubna · 56 models                                 │
//! │ ≡ All models      71 │ Kind:  all  chat  image  tts  …          alt+←/→ │
//! │ ★ Favourites       3 │ ⌕ type to search                                  │
//! │ ──────────────────── │                                                   │
//! │ ● anthropic       12 │ ❯ anthropic/claude-opus-5-5 ●   ✦ 58   1M ◫  free │
//! │ ● bubna           56 │ ──────────────────────────────────────────────── │
//! │ ──────────────────── │   …                                               │
//! │ ○ xai                │ Claude Opus 5.5 · 1M ctx · 128k out · reasoning   │
//! ├──────────────────────┴───────────────────────────────────────────────────┤
//! │ ⏎ use or assign · ↑/↓ models · ← providers · type to search · …          │
//! │ alt+f favourite · alt+z zdr · alt+k capabilities · alt+c compaction       │
//! ╰───────────────────────────────────────────────────────────────────────────╯
//! ```
//!
//! Arrow keys are spatial: ↑/↓ move in the pane that has focus, ← moves focus
//! to the sidebar and → (or Enter) back to the list. Tab toggles the focus;
//! nothing ever changes the scope but moving in the sidebar. Typing always
//! searches. Enter on a model opens the strip under the list: what to use the
//! model for (this session first, then the config's model slots) and, for the
//! session, its thinking level.
//!
//! Everything on screen is a pure function of [`Sources`] plus the palette's
//! own fields, so a keypress, a repaint and a test read the same rows.

use pled_harness_types::{Effort, ModelInfo, ModelKind, ModelRoute};

use crate::ui::model_catalog::{Capability, next_effort, prev_effort, snap_effort, strip_efforts};
use crate::ui::model_palette_roles::Role;
pub use crate::ui::model_palette_rows::{Catalog, Scope, SideEntry, SideRow, Sources};

use pled_harness_app::state::FusionSelectors;
/// How many recently used routes lead the All list (and `prefs.toml` keeps).
pub use pled_harness_app::state::RECENT_CAP;

/// The pane the arrow keys move in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pane {
    Sidebar,
    #[default]
    List,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row<'a> {
    Model {
        model: &'a ModelInfo,
        /// One of the recently used routes leading the All list.
        recent: bool,
        /// Drawn as `provider/model`: a list across providers.
        qualified: bool,
    },
    /// The rule under the recently used routes.
    Separator,
}

impl Row<'_> {
    pub fn selectable(&self) -> bool {
        match self {
            Row::Model { .. } => true,
            Row::Separator => false,
        }
    }

    pub fn model(&self) -> Option<&ModelInfo> {
        match self {
            Row::Model { model, .. } => Some(model),
            Row::Separator => None,
        }
    }
}

/// Where the list selection lands once the row exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// `/model`: the session's route.
    Route(ModelRoute),
    /// `/login`: the first provider that needs a sign-in, once the auth list
    /// names one (it may still be on its way when the picker opens).
    FirstSignIn,
    /// A row the user moved to. Rows rebuild when a list reply or an auth
    /// change lands; the highlight stays on the model rather than on an index
    /// the new rows shifted, so Enter acts on what is highlighted.
    Model { route: ModelRoute, recent: bool },
}

/// Inline progress of a sign-in started from the palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginLine {
    pub provider: String,
    pub text: String,
    pub failed: bool,
}

/// The strip's two rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StripRow {
    #[default]
    Role,
    Thinking,
}

/// Enter on a model: what to use it for, and the session's thinking level.
/// Nothing reaches the daemon or the config until Enter there.
#[derive(Clone, Debug, PartialEq)]
pub struct Strip {
    pub route: ModelRoute,
    /// The roles offered, [`Role::Session`] first.
    pub roles: Vec<Role>,
    pub role: usize,
    /// The levels the model accepts, and the one chosen (the session's own
    /// level snapped onto them).
    pub efforts: Vec<Effort>,
    pub effort: Option<Effort>,
    pub row: StripRow,
    /// The Fusion entry's strip: Lead and Sidekick selectors instead of the
    /// role and thinking rows (which stay empty).
    pub fusion: Option<FusionSelectors>,
}

impl Strip {
    pub fn new(model: &ModelInfo, roles: Vec<Role>, role: Role, effort: Effort) -> Self {
        let efforts = strip_efforts(model);
        Self {
            route: model.route.clone(),
            role: roles.iter().position(|r| *r == role).unwrap_or(0),
            roles,
            effort: if efforts.is_empty() {
                None
            } else {
                snap_effort(model, effort)
            },
            efforts,
            row: StripRow::Role,
            fusion: None,
        }
    }

    /// The strip of the Fusion entry: its two selectors, no role, no thinking.
    pub fn fusion(model: &ModelInfo, selectors: FusionSelectors) -> Self {
        Self {
            route: model.route.clone(),
            roles: vec![Role::Session],
            role: 0,
            efforts: Vec::new(),
            effort: None,
            row: StripRow::Role,
            fusion: Some(selectors),
        }
    }

    pub fn role(&self) -> Role {
        self.roles.get(self.role).copied().unwrap_or(Role::Session)
    }

    /// Whether the thinking row means anything for the chosen role.
    pub fn thinking_applies(&self) -> bool {
        self.role() == Role::Session && !self.efforts.is_empty()
    }

    /// ←/→ along the active row; the thinking row walks the accepted levels.
    pub fn step(&mut self, forward: bool, model: Option<&ModelInfo>) {
        match self.row {
            StripRow::Role => {
                let len = self.roles.len().max(1);
                self.role = if forward {
                    (self.role + 1) % len
                } else {
                    (self.role + len - 1) % len
                };
            }
            StripRow::Thinking => {
                let (Some(model), Some(current)) = (model, self.effort) else {
                    return;
                };
                let next = if forward {
                    next_effort(model, current)
                } else {
                    prev_effort(model, current)
                };
                if let Some(next) = next {
                    self.effort = Some(next);
                }
            }
        }
    }

    /// ↑/↓/Tab: the other row, when the thinking row applies at all.
    pub fn switch_row(&mut self) {
        self.row = match self.row {
            StripRow::Role if self.thinking_applies() => StripRow::Thinking,
            StripRow::Role | StripRow::Thinking => StripRow::Role,
        };
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelPalette {
    pub query: String,
    /// The kind tab: `None` is `all`.
    pub kind: Option<ModelKind>,
    /// The capability filter (`alt+k`).
    pub capability: Capability,
    pub pane: Pane,
    /// The sidebar entry the body shows.
    pub scope: Scope,
    /// Index among the list's *selectable* rows, clamped at use.
    pub cursor: usize,
    /// The first list row on screen, kept between frames so moving inside
    /// the view never shifts it — see [`ModelPalette::window_from`].
    pub scroll: usize,
    /// The row the selection follows while it exists. A new query drops it
    /// (the best match is on top); `cursor` is the fallback.
    anchor: Option<Anchor>,
    /// The Roles view's selection, an index into [`Role::ALL`].
    pub role_cursor: usize,
    /// The thinking level the strip starts from: the session's.
    pub effort: Effort,
    /// Explicit ZDR filter; live config/session restrictions come from `Sources`.
    pub zdr_only: bool,
    /// Opened by Alt+Z: using a model for the session also turns ZDR on.
    pub for_zdr: bool,
    pub login: Option<LoginLine>,
    /// The provider whose logout chord was pressed once; the next press
    /// signs it out, any other key forgets it.
    pub confirm_logout: Option<String>,
    /// Boxed: the palette lives in `Focus`, which stays small.
    pub strip: Option<Box<Strip>>,
    /// Enter on a role in the Roles view: the next Enter on a model assigns it.
    pub assigning: Option<Role>,
}

impl ModelPalette {
    pub fn new(effort: Effort, zdr_only: bool, for_zdr: bool, anchor: Option<Anchor>) -> Self {
        let pane = match anchor {
            Some(Anchor::FirstSignIn) => Pane::Sidebar,
            Some(Anchor::Route(_) | Anchor::Model { .. }) | None => Pane::List,
        };
        Self {
            effort,
            zdr_only: zdr_only || for_zdr,
            for_zdr,
            anchor,
            pane,
            ..Self::default()
        }
    }

    /// The catalog under this palette's query and filters, for one frame.
    pub fn catalog<'a>(&self, src: &Sources<'a>) -> Catalog<'a> {
        Catalog::build(self, src)
    }

    /// The scope the body shows: [`Self::scope`], or, while `/login` waits for
    /// a provider to sign in to, the first one the sidebar offers.
    pub fn shown_scope(&self, catalog: &Catalog) -> Scope {
        match &self.anchor {
            Some(Anchor::FirstSignIn) => catalog.first_sign_in().unwrap_or(self.scope.clone()),
            Some(Anchor::Route(_) | Anchor::Model { .. }) | None => self.scope.clone(),
        }
    }

    /// The list rows the shown scope holds.
    pub fn rows<'a>(&self, src: &Sources<'a>) -> Vec<Row<'a>> {
        let catalog = self.catalog(src);
        catalog.rows(&self.shown_scope(&catalog))
    }

    /// Make a pending `/login` landing the real scope, before a key acts on it.
    pub fn settle_scope(&mut self, src: &Sources) {
        if self.anchor == Some(Anchor::FirstSignIn) {
            let catalog = self.catalog(src);
            if let Some(scope) = catalog.first_sign_in() {
                self.scope = scope;
                self.anchor = None;
            }
        }
    }

    /// The row index of the selection: the anchor while it is present, else
    /// the `cursor`-th selectable row (clamped).
    pub fn selected_index(&self, rows: &[Row]) -> Option<usize> {
        if let Some(index) = self
            .anchor
            .as_ref()
            .and_then(|anchor| anchor_index(anchor, rows))
        {
            return Some(index);
        }
        let selectable: Vec<usize> = selectable(rows).collect();
        selectable
            .get(self.cursor.min(selectable.len().saturating_sub(1)))
            .copied()
    }

    pub fn selected<'r, 'a>(&self, rows: &'r [Row<'a>]) -> Option<&'r Row<'a>> {
        self.selected_index(rows).and_then(|index| rows.get(index))
    }

    /// The first row of a `height`-row window over `rows` that shows
    /// `selected`. The stored start holds while the selection stays inside
    /// it; when the selection leaves, the window moves just enough.
    pub fn window_from(
        stored: usize,
        rows: &[Row],
        selected: Option<usize>,
        height: usize,
    ) -> usize {
        let stored = stored.min(rows.len().saturating_sub(height));
        let Some(sel) = selected.filter(|sel| height > 0 && *sel < rows.len()) else {
            return stored;
        };
        if (stored..stored + height).contains(&sel) {
            stored
        } else if sel > stored {
            sel + 1 - height
        } else {
            sel
        }
    }

    /// Move the list selection by `delta` selectable rows, clamped.
    pub fn move_by(&mut self, delta: isize, rows: &[Row]) {
        let selectable: Vec<usize> = selectable(rows).collect();
        let current = self
            .selected_index(rows)
            .and_then(|index| selectable.iter().position(|i| *i == index))
            .unwrap_or(0);
        let last = selectable.len().saturating_sub(1) as isize;
        self.cursor = (current as isize + delta).clamp(0, last.max(0)) as usize;
        self.anchor = selectable
            .get(self.cursor)
            .and_then(|index| rows.get(*index))
            .and_then(anchor_of);
    }

    /// Land the list selection on `route` once it is listed (nowhere: the top).
    pub fn anchor_on(&mut self, route: Option<ModelRoute>) {
        self.anchor = route.map(Anchor::Route);
    }

    /// Move the Roles view's selection, clamped.
    pub fn move_role(&mut self, delta: isize) {
        let last = Role::ALL.len() as isize - 1;
        self.role_cursor = (self.role_cursor as isize + delta).clamp(0, last) as usize;
    }

    pub fn selected_role(&self) -> Role {
        Role::ALL[self.role_cursor.min(Role::ALL.len() - 1)]
    }

    /// The list changed under the selection: the best match is on top.
    fn reset_selection(&mut self) {
        self.cursor = 0;
        self.scroll = 0;
        if !matches!(self.anchor, Some(Anchor::FirstSignIn)) {
            self.anchor = None;
        }
    }

    pub fn push_char(&mut self, ch: char) {
        if self.query.chars().count() >= crate::paste::FILTER_MAX_CHARS {
            return;
        }
        self.query.push(ch);
        self.searched();
    }

    pub fn push_str(&mut self, text: &str) {
        let room = crate::paste::FILTER_MAX_CHARS.saturating_sub(self.query.chars().count());
        self.query.extend(text.chars().take(room));
        self.searched();
    }

    pub fn backspace(&mut self) {
        self.query.pop();
        self.searched();
    }

    pub fn clear_query(&mut self) {
        self.query.clear();
        self.searched();
    }

    /// Typing always searches models: it takes the list focus, and leaves a
    /// view that lists none (Roles, a provider to sign in to) for All.
    fn searched(&mut self) {
        self.pane = Pane::List;
        if self.scope == Scope::Roles || self.anchor == Some(Anchor::FirstSignIn) {
            self.scope = Scope::All;
            self.anchor = None;
        }
        self.reset_selection();
    }

    /// A sign-in finished: show that provider's models, from the top.
    pub fn follow_provider(&mut self, provider: &str) {
        self.set_scope(Scope::Provider(provider.to_string()));
        self.pane = Pane::List;
    }

    /// Show `scope`'s list, from its top.
    pub fn set_scope(&mut self, scope: Scope) {
        self.scope = scope;
        self.anchor = None;
        self.reset_selection();
    }

    /// A search that empties a provider scope widens to `All` when `All` has
    /// matches, so typing never ends on a blank list while matches exist
    /// elsewhere — and a query nothing matches keeps the scope it was typed in.
    pub fn widen_if_empty(&mut self, src: &Sources) {
        if !matches!(self.scope, Scope::Provider(_) | Scope::Favourites)
            || self.query.trim().is_empty()
            || !self.rows(src).is_empty()
        {
            return;
        }
        let narrow = std::mem::replace(&mut self.scope, Scope::All);
        if self.rows(src).is_empty() {
            self.scope = narrow;
        }
    }

    /// Alt+←/→: the kind tab `delta` away.
    pub fn step_kind(&mut self, delta: isize) {
        self.kind = crate::ui::model_catalog::step_kind(self.kind, delta);
        self.reset_selection();
    }

    /// Alt+K: the next capability filter.
    pub fn cycle_capability(&mut self) {
        self.capability = self.capability.next();
        self.reset_selection();
    }

    /// The level the strip would send for `model`.
    pub fn effort_for(&self, model: &ModelInfo) -> Option<Effort> {
        snap_effort(model, self.effort)
    }
}

/// The anchor that keeps the selection on `row` across a rebuild.
fn anchor_of(row: &Row) -> Option<Anchor> {
    match row {
        Row::Separator => None,
        Row::Model { model, recent, .. } => Some(Anchor::Model {
            route: model.route.clone(),
            recent: *recent,
        }),
    }
}

fn anchor_index(anchor: &Anchor, rows: &[Row]) -> Option<usize> {
    let route_at = |route: &ModelRoute| {
        rows.iter()
            .position(|row| matches!(row, Row::Model { model, .. } if model.route == *route))
    };
    match anchor {
        Anchor::Route(route) => route_at(route),
        Anchor::FirstSignIn => None,
        Anchor::Model { route, recent } => rows
            .iter()
            .position(|row| {
                matches!(row, Row::Model { model, recent: r, .. }
                    if model.route == *route && r == recent)
            })
            // Out of the recent block (or into it): the same model elsewhere.
            .or_else(|| route_at(route)),
    }
}

fn selectable<'r>(rows: &'r [Row]) -> impl Iterator<Item = usize> + 'r {
    rows.iter()
        .enumerate()
        .filter(|(_, row)| row.selectable())
        .map(|(index, _)| index)
}

#[cfg(test)]
#[path = "model_palette_tests.rs"]
mod model_palette_tests;
