//! GUI-only preferences persisted as a flat JSON object in `<state_dir>/gui_prefs.json`
//! (eviction-notice dismissal, Activity rail and detail widths, the ladybug's last walk). Writers merge one key at a time so
//! unrelated keys survive.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use pled_harness_config::Paths;
use pled_harness_types::SessionId;
use serde_json::{Map, Number, Value};

use crate::overlays::models::ModelPickerView;

#[cfg(test)]
#[path = "gui_prefs_tests.rs"]
mod gui_prefs_tests;

const GUI_PREFS_FILE: &str = "gui_prefs.json";
const RAIL_WIDTH_KEY: &str = "rail_width_px";
const RAIL_DETAIL_WIDTH_KEY: &str = "rail_detail_width_px";
const UI_ZOOM_KEY: &str = "ui_zoom_percent";
const PINNED_PROJECTS_KEY: &str = "pinned_projects";
const MODEL_PICKER_VIEW_KEY: &str = "model_picker_view";
const LADYBUG_SHOWN_KEY: &str = "ladybug_shown_ms";
const ONBOARDING_SKIPPED_KEY: &str = "onboarding_provider_skipped";
const CLI_OFFERED_KEY: &str = "cli_command_offered";
const SESSION_SPOILERS_KEY: &str = "session_spoilers";

/// Projects that can be pinned at once; keeps the prefs file and the sidebar bounded.
pub const MAX_PINNED_PROJECTS: usize = 32;
/// Maximum explicit session IDs stored in the spoiler set (either hidden or revealed exceptions).
pub const MAX_SPOILER_IDS: usize = 512;

static GUI_PREFS_LOCK: Mutex<()> = Mutex::new(());

/// Path to the GUI-only preferences file under `paths.state_dir`.
pub fn gui_prefs_file(paths: &Paths) -> PathBuf {
    paths.state_dir.join(GUI_PREFS_FILE)
}

fn read_map(paths: &Paths) -> Map<String, Value> {
    fs::read_to_string(gui_prefs_file(paths))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|val| match val {
            Value::Object(map) => Some(map),
            _ => None,
        })
        .unwrap_or_default()
}

/// Reads one key from the prefs file (`None` when the file/key is missing or invalid).
pub fn load_gui_pref(paths: &Paths, key: &str) -> Option<Value> {
    read_map(paths).remove(key)
}

/// Sets `key` to `value` (or removes it when `None`) while preserving every other key.
pub fn save_gui_pref(paths: &Paths, key: &str, value: Option<Value>) -> std::io::Result<()> {
    let _guard = GUI_PREFS_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    paths.ensure_dirs()?;
    let mut map = read_map(paths);
    match value {
        Some(value) => map.insert(key.to_owned(), value),
        None => map.remove(key),
    };
    let text = serde_json::to_string_pretty(&Value::Object(map))
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    fs::write(gui_prefs_file(paths), text)
}

/// A persisted width in logical pixels (`None` when missing or not a positive number).
fn load_width(paths: &Paths, key: &str) -> Option<f32> {
    load_gui_pref(paths, key)
        .and_then(|v| v.as_f64())
        .map(|w| w as f32)
        .filter(|w| w.is_finite() && *w > 0.0)
}

/// Persists a width rounded to whole pixels; `None` removes the key (back to the default).
fn save_width(paths: &Paths, key: &str, width: Option<f32>) -> std::io::Result<()> {
    let value = width
        .and_then(|w| Number::from_f64(f64::from(w.round())))
        .map(Value::Number);
    save_gui_pref(paths, key, value)
}

/// Persisted Activity rail width in logical pixels (`None` = default width).
pub fn load_rail_width(paths: &Paths) -> Option<f32> {
    load_width(paths, RAIL_WIDTH_KEY)
}

/// Persists the Activity rail width; `None` removes the key (back to the default).
pub fn save_rail_width(paths: &Paths, width: Option<f32>) -> std::io::Result<()> {
    save_width(paths, RAIL_WIDTH_KEY, width)
}

/// Persisted width of the rail's detail column (the second column on wide windows).
pub fn load_rail_detail_width(paths: &Paths) -> Option<f32> {
    load_width(paths, RAIL_DETAIL_WIDTH_KEY)
}

/// Persists the detail column's width; `None` removes the key (back to the default).
pub fn save_rail_detail_width(paths: &Paths, width: Option<f32>) -> std::io::Result<()> {
    save_width(paths, RAIL_DETAIL_WIDTH_KEY, width)
}

/// Persisted UI zoom in percent, clamped to the allowed range (`None` = never changed).
pub fn load_ui_zoom(paths: &Paths) -> Option<u32> {
    load_gui_pref(paths, UI_ZOOM_KEY)
        .and_then(|v| v.as_i64())
        .map(crate::theme::clamp_zoom)
}

/// Persists the UI zoom; 100 removes the key (back to the default).
pub fn save_ui_zoom(paths: &Paths, percent: u32) -> std::io::Result<()> {
    let value = (percent != crate::theme::ZOOM_DEFAULT).then(|| Value::Number(percent.into()));
    save_gui_pref(paths, UI_ZOOM_KEY, value)
}

/// The model picker's Simple / Advanced view; Simple when never chosen or unreadable.
pub fn load_model_picker_view(paths: &Paths) -> ModelPickerView {
    load_gui_pref(paths, MODEL_PICKER_VIEW_KEY)
        .as_ref()
        .and_then(Value::as_str)
        .and_then(ModelPickerView::from_pref)
        .unwrap_or_default()
}

/// Persists the model picker's view.
pub fn save_model_picker_view(paths: &Paths, view: ModelPickerView) -> std::io::Result<()> {
    let value = Value::String(view.as_pref().to_owned());
    save_gui_pref(paths, MODEL_PICKER_VIEW_KEY, Some(value))
}

/// When the ladybug last walked, in Unix milliseconds (`None` = never).
pub fn load_ladybug_shown(paths: &Paths) -> Option<u64> {
    load_gui_pref(paths, LADYBUG_SHOWN_KEY).and_then(|v| v.as_u64())
}

/// Records that the ladybug walked at `at_ms`.
pub fn save_ladybug_shown(paths: &Paths, at_ms: u64) -> std::io::Result<()> {
    save_gui_pref(paths, LADYBUG_SHOWN_KEY, Some(Value::Number(at_ms.into())))
}

/// Whether first-run onboarding was finished without connecting a provider.
pub fn load_onboarding_skipped(paths: &Paths) -> bool {
    load_gui_pref(paths, ONBOARDING_SKIPPED_KEY)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// Persists that onboarding was finished without a provider, so the first-run screen does not
/// come back on the next start.
pub fn save_onboarding_skipped(paths: &Paths, skipped: bool) -> std::io::Result<()> {
    save_gui_pref(
        paths,
        ONBOARDING_SKIPPED_KEY,
        skipped.then_some(Value::Bool(true)),
    )
}

/// Whether the first-launch offer of the `pled` terminal command (macOS app bundle) was shown.
pub fn load_cli_offered(paths: &Paths) -> bool {
    load_gui_pref(paths, CLI_OFFERED_KEY)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// Records that the `pled` command was offered, so it is not offered again (Settings still has it).
pub fn save_cli_offered(paths: &Paths) -> std::io::Result<()> {
    save_gui_pref(paths, CLI_OFFERED_KEY, Some(Value::Bool(true)))
}

/// Project folders pinned to the top of the sidebar, in pin order (capped and de-duplicated;
/// anything that is not a list of paths reads as none).
pub fn load_pinned_projects(paths: &Paths) -> Vec<PathBuf> {
    let Some(Value::Array(items)) = load_gui_pref(paths, PINNED_PROJECTS_KEY) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = Vec::new();
    for item in items {
        let Some(path) = item.as_str().filter(|p| !p.is_empty()).map(PathBuf::from) else {
            continue;
        };
        if out.len() < MAX_PINNED_PROJECTS && !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

/// Persists the pinned projects; an empty list removes the key.
pub fn save_pinned_projects(paths: &Paths, projects: &[PathBuf]) -> std::io::Result<()> {
    let value = (!projects.is_empty()).then(|| {
        Value::Array(
            projects
                .iter()
                .take(MAX_PINNED_PROJECTS)
                .map(|p| Value::String(p.to_string_lossy().into_owned()))
                .collect(),
        )
    });
    save_gui_pref(paths, PINNED_PROJECTS_KEY, value)
}

/// `projects` with `cwd` pinned or unpinned; `None` when that changes nothing (already so, or
/// the pin list is full).
pub fn with_project_pin(projects: &[PathBuf], cwd: &Path, pinned: bool) -> Option<Vec<PathBuf>> {
    let at = projects.iter().position(|p| p == cwd);
    match (pinned, at) {
        (true, None) if projects.len() < MAX_PINNED_PROJECTS => {
            let mut next = projects.to_vec();
            next.push(cwd.to_path_buf());
            Some(next)
        }
        (false, Some(at)) => {
            let mut next = projects.to_vec();
            next.remove(at);
            Some(next)
        }
        (true, None) | (true, Some(_)) | (false, None) => None,
    }
}

/// Persisted chat-title spoiler preferences.
///
/// When `all` is `false`, `ids` lists the explicitly spoilered sessions.
/// When `all` is `true`, every session (including newly created ones) is spoilered except `ids`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionSpoilers {
    pub all: bool,
    pub ids: BTreeSet<SessionId>,
}

impl SessionSpoilers {
    /// Whether this represents the default state (nothing spoilered and not in hide-all mode).
    pub fn is_empty(&self) -> bool {
        !self.all && self.ids.is_empty()
    }

    /// Whether `id` should currently be masked under a spoiler.
    pub fn is_spoilered(&self, id: &SessionId) -> bool {
        if self.all {
            !self.ids.contains(id)
        } else {
            self.ids.contains(id)
        }
    }

    /// Sets spoiler-all mode and clears any per-session exceptions. Returns `true` if changed.
    pub fn set_all(&mut self, spoilered: bool) -> bool {
        if self.all == spoilered && self.ids.is_empty() {
            return false;
        }
        self.all = spoilered;
        self.ids.clear();
        true
    }

    /// Marks `ids` as spoilered or revealed. Returns `true` if the exception set changed.
    pub fn set_many(&mut self, ids: &[SessionId], spoilered: bool) -> bool {
        let mut changed = false;
        for id in ids {
            if spoilered == self.all {
                changed |= self.ids.remove(id);
            } else if self.ids.len() < MAX_SPOILER_IDS {
                changed |= self.ids.insert(id.clone());
            }
        }
        changed
    }

    /// Removes deleted session IDs from the exception set. Returns `true` if changed.
    pub fn prune(&mut self, ids: &[SessionId]) -> bool {
        let mut changed = false;
        for id in ids {
            changed |= self.ids.remove(id);
        }
        changed
    }
}

/// Loads persisted session spoiler preferences (missing or malformed entries read as default).
pub fn load_session_spoilers(paths: &Paths) -> SessionSpoilers {
    let Some(Value::Object(obj)) = load_gui_pref(paths, SESSION_SPOILERS_KEY) else {
        return SessionSpoilers::default();
    };
    let all = obj.get("all").and_then(Value::as_bool).unwrap_or(false);
    let mut ids = BTreeSet::new();
    if let Some(Value::Array(items)) = obj.get("ids") {
        for item in items {
            let Some(raw) = item.as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            if ids.len() >= MAX_SPOILER_IDS {
                break;
            }
            ids.insert(SessionId::new(raw));
        }
    }
    SessionSpoilers { all, ids }
}

/// Persists session spoiler preferences; the default empty state removes the key.
pub fn save_session_spoilers(paths: &Paths, spoilers: &SessionSpoilers) -> std::io::Result<()> {
    let value = (!spoilers.is_empty()).then(|| {
        let mut obj = Map::new();
        obj.insert("all".to_owned(), Value::Bool(spoilers.all));
        obj.insert(
            "ids".to_owned(),
            Value::Array(
                spoilers
                    .ids
                    .iter()
                    .take(MAX_SPOILER_IDS)
                    .map(|id| Value::String(id.as_str().to_owned()))
                    .collect(),
            ),
        );
        Value::Object(obj)
    });
    save_gui_pref(paths, SESSION_SPOILERS_KEY, value)
}

impl super::AppModel {
    /// Remembers the model picker's view: in memory now, in `gui_prefs.json` off the UI thread.
    pub fn set_picker_view(&mut self, view: ModelPickerView) {
        if self.picker_view == view {
            return;
        }
        self.picker_view = view;
        let paths = self.core.paths.clone();
        self.rt_handle.spawn_blocking(move || {
            if let Err(err) = save_model_picker_view(&paths, view) {
                log::warn!("failed to persist the model picker view: {err}");
            }
        });
    }

    /// Writes the skipped-onboarding flag off the UI thread (once, when onboarding is finished).
    pub(crate) fn persist_onboarding_skipped(&self) {
        let paths = self.core.paths.clone();
        self.rt_handle.spawn_blocking(move || {
            if let Err(err) = save_onboarding_skipped(&paths, true) {
                log::warn!("failed to persist the skipped onboarding: {err}");
            }
        });
    }

    /// Writes the "command offered" flag off the UI thread (once, when the offer opens).
    pub(crate) fn persist_cli_offered(&self) {
        let paths = self.core.paths.clone();
        self.rt_handle.spawn_blocking(move || {
            if let Err(err) = save_cli_offered(&paths) {
                log::warn!("failed to persist the terminal command offer: {err}");
            }
        });
    }

    /// Writes the ladybug's last walk off the UI thread (at most once per few days).
    pub fn persist_ladybug_shown(&self, at_ms: u64) {
        let paths = self.core.paths.clone();
        self.rt_handle.spawn_blocking(move || {
            if let Err(err) = save_ladybug_shown(&paths, at_ms) {
                log::warn!("failed to persist the ladybug's last walk: {err}");
            }
        });
    }

    /// Writes the pinned projects off the UI thread (one write per pin toggle).
    pub fn persist_pinned_projects(&self, projects: Vec<PathBuf>) {
        let paths = self.core.paths.clone();
        self.rt_handle.spawn_blocking(move || {
            if let Err(err) = save_pinned_projects(&paths, &projects) {
                log::warn!("failed to persist pinned projects: {err}");
            }
        });
    }

    /// Writes the session spoiler state off the UI thread.
    pub fn persist_session_spoilers(&self, spoilers: SessionSpoilers) {
        let paths = self.core.paths.clone();
        self.rt_handle.spawn_blocking(move || {
            if let Err(err) = save_session_spoilers(&paths, &spoilers) {
                log::warn!("failed to persist session spoilers: {err}");
            }
        });
    }

    /// Writes the UI zoom off the UI thread (one write per key press).
    pub fn persist_ui_zoom(&self, percent: u32) {
        let paths = self.core.paths.clone();
        self.rt_handle.spawn_blocking(move || {
            if let Err(err) = save_ui_zoom(&paths, percent) {
                log::warn!("failed to persist UI zoom: {err}");
            }
        });
    }

    /// Writes the detail column's width off the UI thread (called once per drag end / reset).
    pub fn persist_rail_detail_width(&self, width: Option<f32>) {
        let paths = self.core.paths.clone();
        self.rt_handle.spawn_blocking(move || {
            if let Err(err) = save_rail_detail_width(&paths, width) {
                log::warn!("failed to persist rail detail width: {err}");
            }
        });
    }

    /// Writes the Activity rail width off the UI thread (called once per drag end / reset).
    pub fn persist_rail_width(&self, width: Option<f32>) {
        let paths = self.core.paths.clone();
        self.rt_handle.spawn_blocking(move || {
            if let Err(err) = save_rail_width(&paths, width) {
                log::warn!("failed to persist rail width: {err}");
            }
        });
    }
}
