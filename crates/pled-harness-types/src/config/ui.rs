//! Client presentation, interaction and key binding preferences.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::Ups;

fn default_images() -> String {
    "auto".to_string()
}

fn default_easter_eggs() -> bool {
    true
}

fn default_tool_memory_split() -> bool {
    true
}

fn default_tool_memory_percent() -> u8 {
    TOOL_MEMORY_DEFAULT_PERCENT
}

fn default_analyze_checkpoint_every() -> u32 {
    ANALYZE_CHECKPOINT_DEFAULT
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub ascii_only: bool,
    pub mouse: bool,
    pub auto_copy: bool,
    #[serde(default)]
    pub ups: Ups,
    /// `auto` (COLORTERM detection), `truecolor`, or `ansi`.
    pub color: String,
    /// Max transcript cells kept in the client before older ones are evicted.
    pub transcript_cells: usize,
    /// How images are drawn in the chat: `auto` (detected from the terminal),
    /// `kitty`, `sixel`, `iterm2`, `halfblocks` or `off`.
    #[serde(default = "default_images")]
    pub images: String,
    /// Widest inline image, in terminal columns.
    pub image_max_width: u16,
    /// Tallest inline image, in terminal rows.
    pub image_max_height: u16,
    /// How many of the newest images are drawn with real graphics; older ones
    /// fall back to half blocks.
    pub images_live: u16,
    /// Thumbnails of pasted images above the input.
    pub image_thumbnails: bool,
    /// Keep the pasted image's `@path` in the message text instead of the chip.
    pub image_show_path: bool,
    /// Half blocks where real graphics cannot be drawn (no protocol, past the
    /// live cap, while a payload is encoded); off leaves the space blank.
    pub image_halfblocks: bool,
    /// Vim keybindings for prompt input (`[ui] vim = true`).
    #[serde(default)]
    pub vim: bool,
    /// Show the model's reasoning text in the transcript (`ui.show_thinking`,
    /// redesign §9). Off by default: the reasoning is still recorded, only the
    /// live `Thinking…` line is drawn. The old `ui.thinking` key is migrated
    /// on load (`pled-harness-config`).
    #[serde(default)]
    pub show_thinking: bool,
    /// Where a selected subagent's conversation is shown.
    #[serde(default)]
    pub agent_view: AgentView,
    /// Rare decorations in the GUI (`ui.easter_eggs`); off keeps the window plain.
    #[serde(default = "default_easter_eggs")]
    pub easter_eggs: bool,
    /// Which picker "Open folder" shows (GUI).
    #[serde(default)]
    pub folder_picker: FolderPicker,
    /// Animation clock preset (`smooth` / `balanced` / `eco`): the cadence of
    /// the spinner/pacman tick and of short transient animations, independent
    /// of the content frame rate (`ups`).
    #[serde(default)]
    pub animation: AnimationMode,
    /// Sweep animation on live text (`classic` / `kitt` / `off`): a light band
    /// travelling across the activity label and running tool status.
    #[serde(default)]
    pub shimmer: ShimmerMode,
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
    /// Actions between context-quality checkpoints, for `--analyze-mode`.
    #[serde(default = "default_analyze_checkpoint_every")]
    pub analyze_checkpoint_every: u32,
    /// How the terminal is told that Pled Harness wants attention (a turn finished,
    /// a permission or a question waits) while its window is unfocused.
    pub notify: NotifyMode,
    /// A finished turn notifies only when it ran at least this many seconds.
    pub notify_after_secs: u64,
    /// Keep the terminal window title at `pled · <session> · <state>`.
    pub terminal_title: bool,
    /// Interface language: `auto` (the system's), a built-in code (`en`, `ru`), or the code of
    /// a file in `<config dir>/locales/`. Never reaches the model.
    #[serde(default = "default_language")]
    pub language: String,
}

fn default_language() -> String {
    "auto".to_string()
}

/// `[ui] notify`: the attention signal sent while the terminal is unfocused.
/// Every mode but `off` also rings the bell, which marks the window urgent
/// where desktop notifications are not supported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotifyMode {
    /// OSC 777, OSC 9 or kitty's OSC 99 picked from the terminal's identity, else the bell.
    #[default]
    Auto,
    /// `OSC 777 ; notify` (foot, WezTerm, Ghostty, VTE terminals, urxvt).
    Osc777,
    /// `OSC 9` (iTerm2, Windows Terminal, ConEmu).
    Osc9,
    /// The bell only.
    Bell,
    /// Nothing.
    Off,
}

impl NotifyMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Osc777 => "osc777",
            Self::Osc9 => "osc9",
            Self::Bell => "bell",
            Self::Off => "off",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "auto" => Some(Self::Auto),
            "osc777" => Some(Self::Osc777),
            "osc9" => Some(Self::Osc9),
            "bell" => Some(Self::Bell),
            "off" | "none" | "disabled" => Some(Self::Off),
            _ => None,
        }
    }
}

/// Where a selected subagent's conversation goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentView {
    /// The subagent takes over the conversation column; the main thread comes
    /// back when the subagent is deselected. The default: on a normal terminal
    /// a split column leaves neither conversation readable.
    #[default]
    Replace,
    /// The subagent opens beside the main conversation, splitting the column.
    Panel,
}

impl AgentView {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Replace => "replace",
            Self::Panel => "panel",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "replace" => Some(Self::Replace),
            "panel" => Some(Self::Panel),
            _ => None,
        }
    }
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

/// `[ui] animation`: the preset driving the animation clock, a timer fully
/// separate from the content frame clock (`ups`). `tick_ms` paces the
/// spinner/pacman while activity runs; `fast_tick_ms` paces short transient
/// animations (toast slide/fade, overlay unfold, welcome cascade) — honest
/// 60 fps in the default `smooth` mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnimationMode {
    /// Spinner at ~15 fps, transient animations at ~60 fps.
    #[default]
    Smooth,
    /// Spinner at ~10 fps, transient animations at ~30 fps.
    Balanced,
    /// Spinner at ~4 fps, transient animations at ~14 fps.
    Eco,
}

impl AnimationMode {
    /// The spinner/pacman cadence while animation is active.
    pub fn tick_ms(self) -> u64 {
        match self {
            Self::Smooth => 66,
            Self::Balanced => 100,
            Self::Eco => 240,
        }
    }

    /// The cadence while a short transient animation (overlay unfold, welcome
    /// cascade, toast slide/fade) is on screen.
    pub fn fast_tick_ms(self) -> u64 {
        match self {
            Self::Smooth => 16,
            Self::Balanced => 33,
            Self::Eco => 70,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Smooth => "smooth",
            Self::Balanced => "balanced",
            Self::Eco => "eco",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "smooth" => Some(Self::Smooth),
            "balanced" => Some(Self::Balanced),
            "eco" => Some(Self::Eco),
            _ => None,
        }
    }
}

/// `[ui] shimmer`: the sweep drawn across *live* text — the activity label and
/// a running tool's status. A sweep is a pure function of elapsed animation
/// time, so a degraded cadence drops band positions instead of slowing the
/// band down, exactly like every other animation in the client.
///
/// `off` is a first-class choice, not a fallback: an animated band is motion on
/// a screen some people read for hours, and `off` must cost nothing at all —
/// not even the per-character walk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShimmerMode {
    /// A cosine band sweeping left to right and wrapping, with padding so the
    /// band fades in off-screen and never pops at the text's first cell.
    #[default]
    Classic,
    /// A Knight Rider scanner: one bright head ping-ponging across the text
    /// with a quadratic trail behind it and no leading glow.
    Kitt,
    /// No sweep; live text is drawn in one flat colour.
    Off,
}

impl ShimmerMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Kitt => "kitt",
            Self::Off => "off",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "classic" => Some(Self::Classic),
            "kitt" | "kittt" => Some(Self::Kitt),
            "off" | "none" | "disabled" => Some(Self::Off),
            _ => None,
        }
    }

    /// Whether a sweep is drawn at all.
    pub fn enabled(self) -> bool {
        !matches!(self, Self::Off)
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

/// Default number of actions between context-quality checkpoints: `0`, off. The
/// diagnostic costs a tool schema in every request and requests of its own, so it is
/// opt-in (`ui.analyze_checkpoint_every`), not a cost every user pays.
pub const ANALYZE_CHECKPOINT_DEFAULT: u32 = 0;

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            ascii_only: false,
            mouse: true,
            auto_copy: true,
            ups: Ups::default(),
            color: "auto".to_string(),
            transcript_cells: 500,
            images: default_images(),
            image_max_width: 100,
            image_max_height: 20,
            images_live: 8,
            image_thumbnails: true,
            image_show_path: false,
            image_halfblocks: true,
            vim: false,
            show_thinking: false,
            agent_view: AgentView::default(),
            easter_eggs: true,
            folder_picker: FolderPicker::default(),
            animation: AnimationMode::default(),
            shimmer: ShimmerMode::default(),
            tool_memory_percent: default_tool_memory_percent(),
            tool_memory_split_sessions: true,
            fusion: None,
            analyze_checkpoint_every: default_analyze_checkpoint_every(),
            notify: NotifyMode::default(),
            notify_after_secs: 10,
            terminal_title: true,
            language: default_language(),
        }
    }
}

impl UiConfig {
    pub fn images_enabled(&self) -> bool {
        self.images != "off"
    }
}

/// `[theme]`: which palette to use. `name` is a built-in id or the stem of a
/// `<config dir>/themes/<name>.toml` file; `overrides` patches individual roles
/// on top of it, so a user can tweak one colour without copying a whole theme.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    pub name: String,
    /// Role name (`accent`, `green`, ...) to colour (`#rrggbb`, `red`, `9`).
    pub overrides: BTreeMap<String, String>,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            name: "graphite".to_string(),
            overrides: BTreeMap::new(),
        }
    }
}

/// `[font]`: applied best effort. A terminal application does not own its font;
/// only some emulators expose a control sequence for it, so every field here is
/// a request that may be silently unavailable.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FontConfig {
    pub family: Option<String>,
    pub size: Option<u16>,
    /// `normal` or `bold`; only affects what Pled Harness draws itself.
    pub weight: Option<String>,
}

/// `[keys]`: action name to key binding, e.g. `follow_agent = "alt+f"`, plus
/// the double-Shift hub settings. Unset actions keep their built-in binding.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeysConfig {
    /// Double-tap Shift opens the menu hub (default true; §4.2 of the menu
    /// spec). Named field — not a binding — so `Keymap::from_config` never
    /// sees it as an unknown action.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub double_shift: Option<bool>,
    /// Max milliseconds between the two Shift taps (default 400).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub double_shift_ms: Option<u64>,
    #[serde(flatten)]
    pub bindings: BTreeMap<String, String>,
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
