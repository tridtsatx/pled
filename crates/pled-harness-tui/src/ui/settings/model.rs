//! What the settings screen is looking at, and what a key press asks the host
//! to do about it.
//!
//! The screen is a view of the registry placed by its layout
//! ([`registry::LAYOUT`]): tab → group → row. The state holds the open tab,
//! its rows (or, while a search runs, the hits across every tab), the cursor,
//! the query and the inline editor. A key press comes back as a
//! [`SettingsOutcome`]; nothing here writes the config.

use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pled_harness_config::registry::{self, SettingKind, SettingsTab};
use pled_harness_config::toml;
use pled_harness_types::Config;

pub use super::catalog::{Row, search, tab_rows};
use super::edit::{self, Edit, EditKey};

fn tui_tab_rows(tab: SettingsTab) -> Vec<Row> {
    tab_rows(tab)
        .into_iter()
        .filter(|row| row.entry.is_for_tui())
        .collect()
}

fn tui_search(query: &str) -> Vec<Row> {
    search(query)
        .into_iter()
        .filter(|row| row.entry.is_for_tui())
        .collect()
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod model_tests;

/// What one key press wants the host to carry out.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsOutcome {
    /// The key was the screen's to handle; nothing leaves it.
    Consumed,
    /// Write `value` under `key` and apply it to the live config.
    Commit {
        key: &'static str,
        value: toml::Value,
    },
    /// Drop `key` from the config file, back to the registry default.
    Reset { key: &'static str },
    /// Run a slash command — an `Action` row holds a command, not a value.
    Run { command: &'static str },
    /// Leave the screen. `Esc` only reaches it once the search is cleared.
    Close,
}

/// Selection, search and inline editor of the settings screen.
// Clone/Debug/PartialEq: the state is held by value in `AppState`'s focus.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsState {
    /// The tab open when no search runs (and the one a search returns to
    /// when it ends with no hit).
    tab: SettingsTab,
    /// The open tab's rows, or every search hit while `query` is non-empty.
    rows: Vec<Row>,
    cursor: usize,
    /// First visible row of the cursor's group, sticky between frames.
    scroll: usize,
    query: String,
    /// Hits per tab while a search runs, indexed by [`SettingsTab::index`]. `u16`: a tab has a
    /// few dozen rows, and this array lives inline in the TUI's `Focus`, which grows with every tab.
    counts: [u16; SettingsTab::ALL.len()],
    edit: Option<Edit>,
    error: Option<String>,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsState {
    /// The first tab, its first row.
    pub fn new() -> Self {
        let tab = SettingsTab::ALL[0];
        Self {
            tab,
            rows: tui_tab_rows(tab),
            cursor: 0,
            scroll: 0,
            query: String::new(),
            counts: [0; SettingsTab::ALL.len()],
            edit: None,
            error: None,
        }
    }

    /// Opened on `dotted_key`: its tab, its group, its row. A key the layout
    /// does not place opens the default view.
    pub fn focused(dotted_key: &str) -> Self {
        let mut state = Self::new();
        if let Some(group) = registry::placement(dotted_key) {
            state.open_tab(group.tab);
            state.cursor = state
                .rows
                .iter()
                .position(|row| row.entry.dotted_key == dotted_key)
                .unwrap_or(0);
        }
        state
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn searching(&self) -> bool {
        !self.query.is_empty()
    }

    /// Why the last value was refused, until the cursor moves.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The editor's buffer and cursor while a value is being typed.
    pub fn editing(&self) -> Option<(&str, usize)> {
        self.edit.as_ref().map(|e| (e.buffer.as_str(), e.cursor))
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn selected(&self) -> Option<&Row> {
        self.rows.get(self.cursor)
    }

    /// The tab on screen: the selected hit's tab while searching.
    pub fn shown_tab(&self) -> SettingsTab {
        match self.selected() {
            Some(row) if self.searching() => row.tab,
            _ => self.tab,
        }
    }

    /// Hits in `tab` while a search runs, `None` otherwise.
    pub fn tab_count(&self, tab: SettingsTab) -> Option<usize> {
        self.searching()
            .then(|| usize::from(self.counts[tab.index()]))
    }

    /// The groups of the shown tab, as runs of [`SettingsState::rows`].
    pub fn group_runs(&self) -> Vec<Range<usize>> {
        let tab = self.shown_tab();
        let mut runs: Vec<Range<usize>> = Vec::new();
        for (index, row) in self.rows.iter().enumerate() {
            if row.tab != tab {
                continue;
            }
            match runs.last_mut() {
                Some(run) if run.end == index && self.rows[run.start].group == row.group => {
                    run.end += 1;
                }
                _ => runs.push(index..index + 1),
            }
        }
        runs
    }

    /// The run of rows the cursor's group holds.
    pub fn group_rows(&self) -> Range<usize> {
        self.group_runs()
            .into_iter()
            .find(|run| run.contains(&self.cursor))
            .unwrap_or(0..0)
    }

    /// The rows of the cursor's group a list `height` rows tall shows.
    pub fn window(&self, height: usize) -> Range<usize> {
        let group = self.group_rows();
        let local = visible_range(
            self.scroll,
            self.cursor.saturating_sub(group.start),
            group.len(),
            height,
        );
        group.start + local.start..group.start + local.end
    }

    fn open_tab(&mut self, tab: SettingsTab) {
        self.tab = tab;
        self.rows = tui_tab_rows(tab);
        self.cursor = 0;
        self.scroll = 0;
        self.error = None;
    }

    /// Pin the scroll to what a list `height` rows tall shows now, so the
    /// window only moves when the cursor would leave it.
    fn follow(&mut self, height: usize) {
        let group = self.group_rows();
        self.scroll = self.window(height).start.saturating_sub(group.start);
    }

    /// Move the cursor to `index`, resetting the scroll when the group changes.
    fn select(&mut self, index: usize) {
        let before = self.group_rows();
        self.cursor = index.min(self.rows.len().saturating_sub(1));
        if !before.contains(&self.cursor) {
            self.scroll = 0;
        }
        self.error = None;
    }

    fn move_cursor(&mut self, delta: isize) {
        if self.rows.is_empty() {
            return;
        }
        let last = self.rows.len() as isize - 1;
        self.select((self.cursor as isize + delta).clamp(0, last) as usize);
    }

    /// `←`/`→`: the neighbouring tab. While searching, the neighbouring tab
    /// that has hits, landing on its first one.
    fn move_tab(&mut self, delta: isize) {
        let count = SettingsTab::ALL.len() as isize;
        let from = self.shown_tab().index() as isize;
        if !self.searching() {
            let next = (from + delta).rem_euclid(count) as usize;
            self.open_tab(SettingsTab::ALL[next]);
            return;
        }
        for step in 1..count {
            let tab = SettingsTab::ALL[(from + delta * step).rem_euclid(count) as usize];
            if let Some(first) = self.rows.iter().position(|row| row.tab == tab) {
                self.select(first);
                return;
            }
        }
    }

    /// `tab`/`shift+tab`: the first row of the neighbouring group of the
    /// shown tab, wrapping.
    fn move_group(&mut self, delta: isize) {
        let runs = self.group_runs();
        if runs.is_empty() {
            return;
        }
        let here = runs
            .iter()
            .position(|run| run.contains(&self.cursor))
            .unwrap_or(0) as isize;
        let next = (here + delta).rem_euclid(runs.len() as isize) as usize;
        self.select(runs[next].start);
    }

    fn set_query(&mut self, query: String) {
        if query.is_empty() {
            self.end_search();
            return;
        }
        self.query = query;
        self.rows = tui_search(&self.query);
        self.counts = [0; SettingsTab::ALL.len()];
        for row in &self.rows {
            let count = &mut self.counts[row.tab.index()];
            *count = count.saturating_add(1);
        }
        self.cursor = 0;
        self.scroll = 0;
        self.error = None;
    }

    /// Leave the search on the selected hit, in its own tab — a search is
    /// also a way to get somewhere. With no hit, back to the tab it left.
    fn end_search(&mut self) {
        let landing = self.selected().filter(|_| self.searching()).copied();
        self.query.clear();
        self.counts = [0; SettingsTab::ALL.len()];
        match landing {
            Some(row) => {
                self.open_tab(row.tab);
                let index = self
                    .rows
                    .iter()
                    .position(|r| r.entry.dotted_key == row.entry.dotted_key)
                    .unwrap_or(0);
                self.select(index);
            }
            None => self.open_tab(self.tab),
        }
    }

    /// Pasted text: into the editor while one is open, else into the query.
    pub fn paste(&mut self, text: &str) {
        match self.edit.as_mut() {
            Some(edit) => edit.insert(text),
            None => {
                let room = edit::MAX_CHARS.saturating_sub(self.query.chars().count());
                let mut query = self.query.clone();
                query.extend(text.chars().take(room));
                self.set_query(query);
            }
        }
    }

    /// `ctrl+r` — back to the registry default. An `Action` row is a command,
    /// not a value: removing `mcp.servers` or `keys` would wipe a whole table.
    fn reset_selected(&mut self) -> SettingsOutcome {
        let Some(row) = self.selected() else {
            return SettingsOutcome::Consumed;
        };
        if matches!(row.entry.kind, SettingKind::Action { .. }) {
            return SettingsOutcome::Consumed;
        }
        let key = row.entry.dotted_key;
        self.error = None;
        SettingsOutcome::Reset { key }
    }

    /// `Enter`/`Space`: a bool flips, an enum steps to its next option
    /// (wrapping), a number or a string opens the text input, an action runs
    /// its command.
    fn activate(&mut self, config: &Config) -> SettingsOutcome {
        let Some(entry) = self.selected().map(|row| row.entry) else {
            return SettingsOutcome::Consumed;
        };
        self.error = None;
        let current = registry::read_value(config, entry.dotted_key).unwrap_or_default();
        match entry.kind {
            SettingKind::Bool => SettingsOutcome::Commit {
                key: entry.dotted_key,
                value: toml::Value::Boolean(current != "true"),
            },
            SettingKind::Enum { options } => {
                if options.is_empty() {
                    return SettingsOutcome::Consumed;
                }
                let index = options.iter().position(|o| *o == current);
                let next = options[index.map_or(0, |i| (i + 1) % options.len())];
                SettingsOutcome::Commit {
                    key: entry.dotted_key,
                    value: toml::Value::String(next.to_string()),
                }
            }
            SettingKind::String => {
                // A value picked from a list known at runtime (the languages) steps like an
                // enum; the user can still type any other value by editing the config file.
                if let Some(choices) = super::catalog::dynamic_choices(entry.dotted_key) {
                    let index = choices.iter().position(|c| c.value == current);
                    let next = &choices[index.map_or(0, |i| (i + 1) % choices.len())];
                    return SettingsOutcome::Commit {
                        key: entry.dotted_key,
                        value: toml::Value::String(next.value.clone()),
                    };
                }
                self.edit = Some(Edit::new(current));
                SettingsOutcome::Consumed
            }
            SettingKind::Integer { .. } | SettingKind::Float { .. } => {
                self.edit = Some(Edit::new(current));
                SettingsOutcome::Consumed
            }
            SettingKind::Action { command } => SettingsOutcome::Run { command },
        }
    }

    /// The editor owns the keyboard while it is open: `Enter` validates
    /// through the registry, and a refusal keeps the editor open with the
    /// reason shown instead of writing anything.
    fn on_edit_key(&mut self, key: KeyEvent) -> SettingsOutcome {
        let Some(edit) = self.edit.as_mut() else {
            return SettingsOutcome::Consumed;
        };
        match edit.on_key(key) {
            EditKey::Continue => SettingsOutcome::Consumed,
            EditKey::Cancel => {
                self.edit = None;
                self.error = None;
                SettingsOutcome::Consumed
            }
            EditKey::Submit(buffer) => {
                let Some(entry) = self.selected().map(|row| row.entry) else {
                    self.edit = None;
                    return SettingsOutcome::Consumed;
                };
                // Empty on a key whose default is empty is "unset": the key
                // leaves the file rather than being written as `""`, which a
                // table- or number-typed key (`ui.fusion`, `font.size`)
                // could not load back.
                if buffer.trim().is_empty() && entry.default_value.is_empty() {
                    self.edit = None;
                    self.error = None;
                    return SettingsOutcome::Reset {
                        key: entry.dotted_key,
                    };
                }
                match registry::validate_candidate(entry, &buffer) {
                    Ok(value) => {
                        self.edit = None;
                        self.error = None;
                        SettingsOutcome::Commit {
                            key: entry.dotted_key,
                            value,
                        }
                    }
                    Err(err) => {
                        self.edit = Some(Edit::new(buffer));
                        self.error = Some(err.to_string());
                        SettingsOutcome::Consumed
                    }
                }
            }
        }
    }
}

/// The half-open range of `total` rows a `height`-row list shows, with
/// `cursor` inside it. `scroll` is sticky: the window only moves when the
/// cursor would leave it.
pub fn visible_range(scroll: usize, cursor: usize, total: usize, height: usize) -> Range<usize> {
    if total == 0 || height == 0 {
        return 0..0;
    }
    let height = height.min(total);
    let start = scroll.min(total - height);
    let start = if cursor < start {
        cursor
    } else if cursor >= start + height {
        cursor + 1 - height
    } else {
        start
    };
    start..start + height
}

/// One key press against the screen. `rows_visible` is the list height the
/// host measured, what makes a page key a page. `config` is the live one, so
/// a toggle flips what the user actually has.
pub fn on_key(
    state: &mut SettingsState,
    key: KeyEvent,
    config: &Config,
    rows_visible: usize,
) -> SettingsOutcome {
    if state.edit.is_some() {
        return state.on_edit_key(key);
    }
    let plain = !key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    let page = rows_visible.max(1) as isize;
    match key.code {
        // Two-stage `Esc`: a running search is cleared first.
        KeyCode::Esc if state.searching() => state.end_search(),
        KeyCode::Esc => return SettingsOutcome::Close,
        KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            return state.reset_selected();
        }
        // `Space` changes the row, unless a search is running: then it is
        // the space between two search words.
        KeyCode::Char(' ') if plain && !state.searching() => return state.activate(config),
        KeyCode::Char(c) if plain => {
            let mut query = state.query.clone();
            query.push(c);
            state.set_query(query);
        }
        KeyCode::Backspace if state.searching() => {
            let mut query = state.query.clone();
            query.pop();
            state.set_query(query);
        }
        KeyCode::Enter => return state.activate(config),
        KeyCode::Left => state.move_tab(-1),
        KeyCode::Right => state.move_tab(1),
        KeyCode::Tab => state.move_group(1),
        KeyCode::BackTab => state.move_group(-1),
        KeyCode::Up => state.move_cursor(-1),
        KeyCode::Down => state.move_cursor(1),
        KeyCode::PageUp => state.move_cursor(-page),
        KeyCode::PageDown => state.move_cursor(page),
        KeyCode::Home => state.select(0),
        KeyCode::End => state.select(state.rows.len().saturating_sub(1)),
        _ => {}
    }
    state.follow(rows_visible);
    SettingsOutcome::Consumed
}
