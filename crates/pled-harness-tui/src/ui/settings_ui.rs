//! Entry point for the settings screen: the one place that knows how a value
//! leaves the screen and lands in the config file.
//!
//! The screen itself (`crate::ui::settings`) is pure — it reads the registry
//! and the live `Config`, and answers a key press with a `SettingsOutcome`.
//! Carrying that out is [`commit`]'s job: writing the owning file, applying
//! the value to the running client, and asking the daemon for a marketplace
//! catalogue when the user changes one. A host wires [`open`], [`draw`] and
//! [`commit`] and nothing else.

use crossterm::event::KeyEvent;
use pled_harness_config::registry;
use pled_harness_i18n::t;
use pled_harness_types::ToastLevel;
use ratatui::Frame;
use ratatui::layout::Rect;

use pled_harness_render::RenderOptions;

use crate::keys::Action;
use crate::state::{AppState, Focus, Overlay};
use crate::ui::settings::{self, SettingsOutcome, SettingsState};

#[cfg(test)]
#[path = "settings_ui_tests.rs"]
mod settings_ui_tests;

/// Open the screen. A pending `settings_focus_key` (a search result) is
/// consumed: the screen opens on that key's tab, group and row.
pub fn open(state: &mut AppState) {
    let ui = match state.settings_focus_key.take() {
        Some(key) => SettingsState::focused(&key),
        None => SettingsState::new(),
    };
    state.focus = Focus::Overlay(Overlay::Settings { ui });
    state.dirty = true;
}

/// Draw the overlay into `area`.
///
/// `area` is whatever the host reserved; the overlay fills it and never asks
/// for a different one, so a narrow terminal gets a narrower overlay rather
/// than a request to resize.
pub fn draw(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    ui: &SettingsState,
    opts: &RenderOptions,
) {
    settings::draw(frame, area, &state.config, ui, opts);
}

/// What the host should do with the key it just handed over.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsResult {
    /// The overlay stays open; these actions go out.
    Stay(Vec<Action>),
    /// The overlay closes.
    Close,
}

/// Feed one key to the screen and carry out whatever it asks for.
///
/// A commit only the daemon can apply — a new plugin marketplace — comes back
/// as an action for the host to dispatch rather than as a local edit.
pub fn commit(
    state: &mut AppState,
    ui: &mut SettingsState,
    key: KeyEvent,
    area: Rect,
) -> SettingsResult {
    match settings::on_key(ui, key, &state.config, settings::list_height(area)) {
        SettingsOutcome::Consumed => SettingsResult::Stay(vec![]),
        SettingsOutcome::Close => SettingsResult::Close,
        SettingsOutcome::Commit { key, value } => {
            SettingsResult::Stay(apply_value(state, key, value))
        }
        SettingsOutcome::Reset { key } => SettingsResult::Stay(reset_value(state, key)),
        SettingsOutcome::Run { command } => {
            SettingsResult::Stay(crate::commands::execute(state, command))
        }
    }
}

/// Write `key = value` into the owning config file and apply it to the live
/// `state.config`. A failed write toasts; the in-memory apply runs regardless,
/// matching what the file will hold the next time it saves.
pub(crate) fn apply_value(
    state: &mut AppState,
    key: &str,
    value: pled_harness_config::toml::Value,
) -> Vec<Action> {
    if let Err(e) = pled_harness_config::update_config_value(&state.paths, key, value.clone()) {
        log::warn!("failed to write config key '{key}': {e}");
        state.push_toast(
            ToastLevel::Error,
            t!("tui-toast-config-failed-title"),
            Some(e.to_string()),
            std::time::Instant::now(),
        );
    }
    registry::apply_to_config(&mut state.config, key, &value);
    state.apply_runtime_config(key);
    if key.starts_with("mcp") {
        state.invalidate_cache(crate::cache::ListKind::McpServers);
        state.invalidate_cache(crate::cache::ListKind::Commands);
    }
    if key.starts_with("plugins.") {
        state.invalidate_cache(crate::cache::ListKind::Plugins);
        state.invalidate_cache(crate::cache::ListKind::Marketplace);
        state.invalidate_cache(crate::cache::ListKind::Commands);
    }
    if key == "plugins.marketplace" {
        state.marketplace.clear();
    }
    state.dirty = true;
    runtime_actions(state, key)
}

/// Back to the registry default: the key leaves the owning config file, the
/// in-memory value follows it, and the runtime is told.
pub(crate) fn reset_value(state: &mut AppState, key: &str) -> Vec<Action> {
    if let Err(e) = pled_harness_config::remove_config_value(&state.paths, key) {
        log::warn!("failed to remove config key '{key}': {e}");
        state.push_toast(
            ToastLevel::Error,
            t!("tui-toast-config-failed-title"),
            Some(e.to_string()),
            std::time::Instant::now(),
        );
    }
    registry::reset_in_config(&mut state.config, key);
    state.apply_runtime_config(key);
    if key == "plugins.marketplace" {
        state.marketplace.clear();
    }
    state.dirty = true;
    runtime_actions(state, key)
}

/// The one setting whose value the client cannot apply to itself: a new
/// marketplace is a catalogue only the daemon can fetch.
fn runtime_actions(state: &AppState, key: &str) -> Vec<Action> {
    if key != "plugins.marketplace" {
        return vec![];
    }
    let source = state.config.plugins.marketplace.clone();
    if source.is_empty() {
        return vec![];
    }
    vec![Action::Send(
        pled_harness_types::Request::BrowseMarketplace {
            source,
            query: String::new(),
        },
    )]
}
