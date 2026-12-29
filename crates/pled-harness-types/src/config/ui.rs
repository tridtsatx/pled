//! Client presentation, interaction and key binding preferences.

use serde::{Deserialize, Serialize};

fn default_easter_eggs() -> bool {
    true
}

fn default_tool_memory_split() -> bool {
    true
}

fn default_tool_memory_percent() -> u8 {
    TOOL_MEMORY_DEFAULT_PERCENT
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub auto_copy: bool,
    /// Max transcript cells kept in the client before older ones are evicted.
    pub transcript_cells: usize,
    /// Open reasoning as it streams, instead of leaving it collapsed.
    #[serde(default)]
    pub show_thinking: bool,
    /// Simplified interface for newcomers (`ui.beginner_mode`): hides technical panels,
    /// meters and advanced settings, and locks reasoning effort to xhigh (fallback high).
    #[serde(default)]
    pub beginner_mode: bool,
    /// Rare decorations in the GUI (`ui.easter_eggs`); off keeps the window plain.
    #[serde(default = "default_easter_eggs")]
    pub easter_eggs: bool,
    /// Which picker "Open folder" shows (GUI).
    #[serde(default)]
    pub folder_picker: FolderPicker,
    /// Where a new session starts when no folder is explicitly chosen.
    #[serde(default)]
    pub new_session_dir: NewSessionDir,
    /// Custom folder used when `ui.new_session_dir = "custom"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_session_custom_dir: Option<String>,
    /// Which model a new session starts with when none is explicitly picked.
    #[serde(default)]
    pub new_session_model: NewSessionModel,
    /// Custom `provider/model` route used when `ui.new_session_model = "custom"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_session_custom_model: Option<String>,
    /// Ceiling for one tool process, in percent of machine RAM. `0` disables
    /// the ceiling entirely. The runtime is the authority on what it can
    /// actually enforce; this is the number it is given.
    #[serde(default = "default_tool_memory_percent")]
    pub tool_memory_percent: u8,
    /// Split the ceiling between concurrent sessions instead of applying it to
    /// each one: two sessions get half each, so the machine as a whole stays
    /// inside the ceiling.
    ///
    /// The default is named rather than `#[serde(default)]`: a bare
    /// `#[serde(default)]` on a `bool` field resolves to `false`, not to the
    /// container's default, so a config that omits the key would silently
    /// un-split the ceiling.
    #[serde(default = "default_tool_memory_split")]
    pub tool_memory_split_sessions: bool,
    /// Planner/implementer pair. `None` = no fusion: one model per turn.
    #[serde(default)]
    pub fusion: Option<FusionConfig>,
    /// A finished turn notifies only when it ran at least this many seconds.
    pub notify_after_secs: u64,
    /// Show native OS notifications when the window is unfocused (default off).
    #[serde(default)]
    pub desktop_notifications: bool,
    /// Reflect active session title and status in the OS window title (default off).
    #[serde(default)]
    pub live_window_title: bool,
    /// Interface language: `auto` (the system's), a built-in code (`en`, `ru`), or the code of
    /// a file in `<config dir>/locales/`. Never reaches the model.
    #[serde(default = "default_language")]
    pub language: String,
}

fn default_language() -> String {
    "auto".to_string()
}

/// `[ui] folder_picker`: which picker "Open folder" shows in the GUI.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FolderPicker {
    /// The in-app path picker (typed path with a live listing).
    #[default]
    Builtin,
    /// The platform's native folder dialog.
    System,
}

impl FolderPicker {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Builtin => "builtin",
            Self::System => "system",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "builtin" => Some(Self::Builtin),
            "system" => Some(Self::System),
            _ => None,
        }
    }
}

/// `[ui] new_session_dir`: where a new session starts when no folder is explicitly chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewSessionDir {
    /// Start in the user's home directory (`~`).
    #[default]
    Home,
    /// Start in the folder of the current or most recent session.
    Last,
    /// Start in the folder Pled Harness was launched from.
    Launch,
    /// Start in `ui.new_session_custom_dir` (falling back to home if empty).
    Custom,
}

impl NewSessionDir {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Last => "last",
            Self::Launch => "launch",
            Self::Custom => "custom",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "home" => Some(Self::Home),
            "last" => Some(Self::Last),
            "launch" => Some(Self::Launch),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

/// `[ui] new_session_model`: which model a new session starts on when none is explicitly chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewSessionModel {
    /// Inherit from the current session (or the last remembered choice in `prefs.toml`).
    #[default]
    Last,
    /// Use `provider.default` (or the daemon's default chat model).
    Default,
    /// Use `ui.new_session_custom_model` (falling back to `last` when unset or invalid).
    Custom,
}

impl NewSessionModel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Last => "last",
            Self::Default => "default",
            Self::Custom => "custom",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "last" => Some(Self::Last),
            "default" => Some(Self::Default),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

/// `[ui] fusion`: a second, cheaper model that implements what the primary one
/// planned. A pipeline, not a preference: the planner reads the repository and
/// returns a plan, the implementer turns that plan into edits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FusionConfig {
    /// Route for the model that thinks — `provider/model`.
    pub planner: String,
    /// Route for the model that implements, `provider/model`.
    pub implementer: String,
}

/// Lowest and highest `[ui] tool_memory` accepts, in percent of machine RAM.
/// Below the floor a ceiling stops being a safety limit and starts being an
/// outage; above the ceiling there is nothing left to protect.
pub const TOOL_MEMORY_MIN_PERCENT: u8 = 5;
pub const TOOL_MEMORY_MAX_PERCENT: u8 = 100;

/// Default ceiling for a tool process, as a percent of machine RAM. `0` means
/// no ceiling at all — the setting exists to stop one runaway script from
/// taking the machine down with an OOM kill, not to make small machines
/// unusable.
pub const TOOL_MEMORY_DEFAULT_PERCENT: u8 = 80;

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            auto_copy: true,
            transcript_cells: 500,
            show_thinking: false,
            beginner_mode: false,
            easter_eggs: true,
            folder_picker: FolderPicker::default(),
            new_session_dir: NewSessionDir::default(),
            new_session_custom_dir: None,
            new_session_model: NewSessionModel::default(),
            new_session_custom_model: None,
            tool_memory_percent: default_tool_memory_percent(),
            tool_memory_split_sessions: true,
            fusion: None,
            notify_after_secs: 10,
            desktop_notifications: false,
            live_window_title: false,
            language: default_language(),
        }
    }
}

/// `[keys]`: double-Shift menu gesture preferences.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeysConfig {
    /// Double-tap Shift opens the menu hub (default true).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub double_shift: Option<bool>,
    /// Max milliseconds between the two Shift taps (default 400).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub double_shift_ms: Option<u64>,
}

impl KeysConfig {
    /// Whether the double-Shift gesture opens the menu hub.
    pub fn double_shift_enabled(&self) -> bool {
        self.double_shift.unwrap_or(true)
    }

    /// The pair window in milliseconds.
    pub fn double_shift_threshold_ms(&self) -> u64 {
        self.double_shift_ms.unwrap_or(400)
    }
}
