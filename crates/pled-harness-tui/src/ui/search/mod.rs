//! The Shift Shift search (spec §3): one ranked list over everything the app
//! can open — commands, settings, themes, models, sessions, project files,
//! keybindings and the hub's sections — with category chips on top.
//!
//! [`SearchState`] lives in `Overlay::Search`. The candidates are collected
//! once when it opens and again only after something lands from the daemon
//! or a background job ([`SearchState::sources_changed`]) — the next query
//! change re-reads them then. Matching runs only when the query changes
//! ([`SearchState::push`] and friends call `refresh`); a frame paints the
//! stored hits and never re-scores, a category step only filters them, and
//! nothing here arms a timer. Key handling and the Enter actions live in
//! `keys_search`.

mod draw;
mod rank;
mod sources;

#[cfg(test)]
#[path = "rank_tests.rs"]
mod rank_tests;

#[cfg(test)]
#[path = "draw_tests.rs"]
mod draw_tests;

#[cfg(test)]
#[path = "files_tests.rs"]
mod files_tests;

use std::collections::VecDeque;

use pled_harness_i18n::t;
use pled_harness_types::ModelRoute;
use ratatui::style::Style;

use crate::state::AppState;
use crate::ui::menu::MenuId;

pub use draw::{area, draw, list_capacity};
pub(crate) use draw::{block, divider, ink, put, tail_to_width};

/// One result family. The order here is the chip order and the tie-break
/// between equally scored hits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Command,
    Setting,
    Theme,
    Model,
    Session,
    File,
    Key,
    /// The hub's sections — the empty-query list (spec §3).
    Menu,
}

impl Category {
    pub const ALL: [Category; 8] = [
        Self::Command,
        Self::Setting,
        Self::Theme,
        Self::Model,
        Self::Session,
        Self::File,
        Self::Key,
        Self::Menu,
    ];

    pub fn index(self) -> usize {
        match self {
            Self::Command => 0,
            Self::Setting => 1,
            Self::Theme => 2,
            Self::Model => 3,
            Self::Session => 4,
            Self::File => 5,
            Self::Key => 6,
            Self::Menu => 7,
        }
    }

    /// The right-hand category column of a row.
    pub fn name(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Setting => "setting",
            Self::Theme => "theme",
            Self::Model => "model",
            Self::Session => "session",
            Self::File => "file",
            Self::Key => "key",
            Self::Menu => "menu",
        }
    }

    /// The chip label — and the word the haystack carries, so typing
    /// `theme` (or `themes`) lists the themes.
    pub fn plural(self) -> &'static str {
        match self {
            Self::Command => "commands",
            Self::Setting => "settings",
            Self::Theme => "themes",
            Self::Model => "models",
            Self::Session => "sessions",
            Self::File => "files",
            Self::Key => "keys",
            Self::Menu => "menu",
        }
    }

    /// The right-hand category column of a row, in the active language.
    pub fn localized_name(self) -> String {
        match self {
            Self::Command => t!("tui-search-cat-command"),
            Self::Setting => t!("tui-search-cat-setting"),
            Self::Theme => t!("tui-search-cat-theme"),
            Self::Model => t!("tui-search-cat-model"),
            Self::Session => t!("tui-search-cat-session"),
            Self::File => t!("tui-search-cat-file"),
            Self::Key => t!("tui-search-cat-key"),
            Self::Menu => t!("tui-search-cat-menu"),
        }
    }

    /// The chip label, in the active language.
    pub fn localized_plural(self) -> String {
        match self {
            Self::Command => t!("tui-search-cat-commands"),
            Self::Setting => t!("tui-search-cat-settings"),
            Self::Theme => t!("tui-search-cat-themes"),
            Self::Model => t!("tui-search-cat-models"),
            Self::Session => t!("tui-search-cat-sessions"),
            Self::File => t!("tui-search-cat-files"),
            Self::Key => t!("tui-search-cat-keys"),
            Self::Menu => t!("tui-search-cat-menu"),
        }
    }

    pub fn icon(self, ascii: bool) -> &'static str {
        match (self, ascii) {
            (Self::Command, false) => "⌘",
            (Self::Setting, false) => "⚙",
            (Self::Theme, false) => "◐",
            (Self::Model, false) => "◆",
            (Self::Session, false) => "◷",
            (Self::File, false) => "▤",
            (Self::Key, false) => "⌨",
            (Self::Menu, false) => "▸",
            (Self::Command, true) => "/",
            (Self::Setting, true) => "*",
            (Self::Theme, true) => "o",
            (Self::Model, true) => "+",
            (Self::Session, true) => "@",
            (Self::File, true) => "#",
            (Self::Key, true) => "^",
            (Self::Menu, true) => ">",
        }
    }

    pub fn tone(self, theme: &pled_harness_render::Theme) -> Style {
        match self {
            Self::Command => theme.violet,
            Self::Setting => theme.cyan,
            Self::Theme => theme.accent,
            Self::Model => theme.fg,
            Self::Session => theme.green,
            Self::File | Self::Menu => theme.dim,
            Self::Key => theme.yellow,
        }
    }
}

/// What Enter on a hit does — one variant per source (spec §3). Also the
/// identity of a hit: the recents list stores targets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Run `/name`, or put `/name ` into the prompt when it needs arguments.
    Command {
        name: String,
        insert: bool,
    },
    /// Open the settings screen on this dotted key.
    Setting(&'static str),
    Theme(String),
    Model(ModelRoute),
    /// Resume this session id.
    Session(String),
    /// Put `@path ` into the prompt.
    File(String),
    /// Open the Keybindings level on this action (its TOML name).
    Key(&'static str),
    /// A hub section that descends into a menu level.
    Menu(MenuId),
    /// A hub row with its own action (the Theme and Model pickers) — the
    /// root menu's `on_row` runs it.
    HubRow(String),
}

impl Target {
    pub fn category(&self) -> Category {
        match self {
            Self::Command { .. } => Category::Command,
            Self::Setting(_) => Category::Setting,
            Self::Theme(_) => Category::Theme,
            Self::Model(_) => Category::Model,
            Self::Session(_) => Category::Session,
            Self::File(_) => Category::File,
            Self::Key(_) => Category::Key,
            Self::Menu(_) | Self::HubRow(_) => Category::Menu,
        }
    }
}

/// One row of the list, ready to paint.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub target: Target,
    pub label: String,
    /// Green tail after the label (`current`).
    pub extra: Option<&'static str>,
    /// Dim text at the description column.
    pub desc: String,
    /// The detail line under the list: `head` in accent, then `detail` dim.
    pub head: String,
    pub detail: String,
    /// Grapheme indices of `label` the query matched — highlighted.
    pub highlights: Vec<usize>,
    /// Leading graphemes of `label` the matcher does not see (the `/` of a
    /// command), so `theme` ranks `/theme` like any word start.
    pub(crate) skip: usize,
}

/// Targets opened from the search, most recent first — the empty-query
/// list shows them above the hub (spec §3). Capped at [`Recents::CAP`]; each
/// is re-resolved against the live sources, so a target that went away
/// simply does not show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recents(VecDeque<Target>);

impl Recents {
    pub const CAP: usize = 5;

    pub fn push(&mut self, target: Target) {
        self.0.retain(|t| t != &target);
        self.0.push_front(target);
        self.0.truncate(Self::CAP);
    }

    pub fn iter(&self) -> impl Iterator<Item = &Target> {
        self.0.iter()
    }
}

/// Chars the query holds — same cap as the other filter lines.
const QUERY_MAX_CHARS: usize = crate::paste::FILTER_MAX_CHARS;

/// The open search: query, category filter, selection and the ranked hits.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchState {
    query: String,
    category: Option<Category>,
    /// Index into the category-filtered list.
    selected: usize,
    /// First visible row of the filtered list.
    scroll: usize,
    hits: Vec<Hit>,
    /// True per-category match counts (before the per-category cap).
    counts: [usize; Category::ALL.len()],
    /// Every source's rows, collected on open (each source is capped, see
    /// `sources`) and dropped with the search.
    candidates: Vec<Hit>,
    /// Something the sources read may have changed since `candidates` was
    /// collected; the next `refresh` collects again.
    stale: bool,
    /// User theme names, read once when the search opens — a disk listing
    /// has no place on a keystroke.
    user_themes: Vec<String>,
    /// The key that opens the search, for the title's right side.
    key: Option<String>,
}

impl SearchState {
    /// The search as Shift Shift opens it: empty query, hub + recents.
    pub fn open(state: &AppState) -> Self {
        let mut search = Self {
            query: String::new(),
            category: None,
            selected: 0,
            scroll: 0,
            hits: Vec::new(),
            counts: [0; Category::ALL.len()],
            candidates: Vec::new(),
            stale: true,
            user_themes: pled_harness_config::user_theme_names(&state.paths),
            key: crate::ui::footer::search_key(state),
        };
        search.refresh(state);
        search
    }

    /// Back from a hub level the search opened (Esc on its last level): the
    /// sources are read afresh — that level may have changed them — and the
    /// query, category and selected target are kept where they still exist.
    pub fn resume(mut self, state: &AppState, rows: usize) -> Self {
        let selected = self.selected_hit().map(|hit| hit.target.clone());
        let category = self.category;
        self.stale = true;
        self.refresh(state);
        if !self.query.trim().is_empty() {
            self.category = category;
        }
        if let Some(at) = selected.and_then(|t| self.visible().position(|h| h.target == t)) {
            self.selected = at;
            self.follow(rows);
        }
        self
    }

    /// A daemon event or background result landed: what the sources read
    /// may differ now. Cheap — the collecting waits for the next query
    /// change.
    pub fn sources_changed(&mut self) {
        self.stale = true;
    }

    /// A search showing exactly `hits` — the render tests' mockup content.
    #[cfg(test)]
    pub(crate) fn with_hits(query: &str, hits: Vec<Hit>) -> Self {
        let mut counts = [0; Category::ALL.len()];
        for hit in &hits {
            counts[hit.target.category().index()] += 1;
        }
        Self {
            query: query.to_string(),
            category: None,
            selected: 0,
            scroll: 0,
            hits,
            counts,
            candidates: Vec::new(),
            stale: false,
            user_themes: Vec::new(),
            key: Some("shift shift".to_string()),
        }
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// The key that opens the search, as the footer hints it.
    pub fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }

    pub fn category(&self) -> Option<Category> {
        self.category
    }

    pub fn count(&self, category: Category) -> usize {
        self.counts[category.index()]
    }

    /// The `N results` figure: matches in the active category, or all.
    pub fn total(&self) -> usize {
        match self.category {
            Some(c) => self.count(c),
            None => self.counts.iter().sum(),
        }
    }

    /// The list as shown: hits of the active category, in rank order.
    pub fn visible(&self) -> impl Iterator<Item = &Hit> {
        let category = self.category;
        self.hits
            .iter()
            .filter(move |h| category.is_none_or(|c| h.target.category() == c))
    }

    pub fn visible_len(&self) -> usize {
        self.visible().count()
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn scroll(&self) -> usize {
        self.scroll
    }

    pub fn selected_hit(&self) -> Option<&Hit> {
        self.visible().nth(self.selected)
    }

    pub fn push(&mut self, c: char, state: &AppState) {
        if self.query.chars().count() < QUERY_MAX_CHARS {
            self.query.push(c);
            self.refresh(state);
        }
    }

    pub fn push_str(&mut self, text: &str, state: &AppState) {
        let room = QUERY_MAX_CHARS.saturating_sub(self.query.chars().count());
        let before = self.query.len();
        self.query.extend(text.chars().take(room));
        if self.query.len() != before {
            self.refresh(state);
        }
    }

    pub fn pop(&mut self, state: &AppState) {
        if self.query.pop().is_some() {
            self.refresh(state);
        }
    }

    /// `ctrl+u`: back to the hub list.
    pub fn clear(&mut self, state: &AppState) {
        if !self.query.is_empty() {
            self.query.clear();
            self.refresh(state);
        }
    }

    /// Move the selection by `delta` rows, clamped; `rows` is how many the
    /// list shows, so the window follows the selection.
    pub fn move_by(&mut self, delta: isize, rows: usize) {
        let len = self.visible_len();
        if len == 0 {
            return;
        }
        let last = len as isize - 1;
        self.selected = (self.selected as isize + delta).clamp(0, last) as usize;
        self.follow(rows);
    }

    /// Tab / shift+Tab: step `all` → each category with matches → `all`.
    pub fn cycle_category(&mut self, dir: isize) {
        let mut ring: Vec<Option<Category>> = vec![None];
        ring.extend(
            Category::ALL
                .into_iter()
                .filter(|c| self.count(*c) > 0 || self.category == Some(*c))
                .map(Some),
        );
        let at = ring.iter().position(|c| *c == self.category).unwrap_or(0) as isize;
        let next = (at + dir).rem_euclid(ring.len() as isize) as usize;
        self.category = ring[next];
        self.selected = 0;
        self.scroll = 0;
    }

    /// Re-rank, collecting the sources first when they may have changed.
    /// The one place matching runs.
    fn refresh(&mut self, state: &AppState) {
        if self.stale {
            self.candidates = sources::collect(state, &self.user_themes);
            self.stale = false;
        }
        let files = state.file_index.ready_for(&state.cwd()).map(|i| &**i);
        let (hits, counts) = if self.query.trim().is_empty() {
            // Back to the hub: a category picked for the last query would
            // only hide it.
            self.category = None;
            rank::empty(&self.candidates, &state.search_recents, files)
        } else {
            rank::rank(&self.query, &self.candidates, files)
        };
        self.hits = hits;
        self.counts = counts;
        self.selected = 0;
        self.scroll = 0;
    }

    /// Keep the selected row inside the `rows`-tall window.
    fn follow(&mut self, rows: usize) {
        let rows = rows.max(1);
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + rows {
            self.scroll = self.selected + 1 - rows;
        }
    }
}
