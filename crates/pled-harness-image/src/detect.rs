//! Graphics protocol detection from terminal environment variables, and the
//! `[ui] images` setting that overrides it.

use std::sync::OnceLock;

#[cfg(test)]
#[path = "detect_tests.rs"]
mod detect_tests;

/// How a terminal can draw pixels inside the cell grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GraphicsProtocol {
    /// Kitty graphics with Unicode placeholders (kitty, Ghostty): the image is
    /// drawn by ordinary text cells, so it scrolls and clips with the text.
    Kitty,
    /// iTerm2 inline images, OSC 1337 (iTerm2, WezTerm).
    Iterm2,
    /// Sixel (foot, mlterm, xterm builds that advertise it).
    Sixel,
    /// Unicode half blocks (`▀`): works on any truecolor terminal.
    HalfBlocks,
}

impl GraphicsProtocol {
    /// Whether the protocol draws real pixels (anything but half blocks).
    pub fn is_graphics(self) -> bool {
        match self {
            Self::Kitty | Self::Iterm2 | Self::Sixel => true,
            Self::HalfBlocks => false,
        }
    }

    /// The `[ui] images` value naming this protocol.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Kitty => "kitty",
            Self::Iterm2 => "iterm2",
            Self::Sixel => "sixel",
            Self::HalfBlocks => "halfblocks",
        }
    }

    /// The protocol `[ui] images = setting` asks for: `auto` (and anything
    /// unknown) takes `detected`, `off` draws no pictures (`None`).
    pub fn from_setting(setting: &str, detected: GraphicsProtocol) -> Option<GraphicsProtocol> {
        match setting {
            "off" => None,
            "kitty" => Some(Self::Kitty),
            "sixel" => Some(Self::Sixel),
            "iterm2" => Some(Self::Iterm2),
            "halfblocks" => Some(Self::HalfBlocks),
            _ => Some(detected),
        }
    }
}

static DETECTED: OnceLock<GraphicsProtocol> = OnceLock::new();

/// Detect once, from the environment only — no terminal queries, no timers.
pub fn detect() -> GraphicsProtocol {
    *DETECTED.get_or_init(|| detect_from(&|k| std::env::var(k).ok()))
}

static MULTIPLEXER: OnceLock<bool> = OnceLock::new();

/// Whether this process runs inside tmux, screen or zellij (environment only).
pub fn in_multiplexer() -> bool {
    *MULTIPLEXER.get_or_init(|| in_multiplexer_from(&|k| std::env::var(k).ok()))
}

/// A multiplexer (`TMUX`, `STY`, `ZELLIJ`, non-empty) sits between us and the
/// terminal: it drops or misplaces graphics escapes that are not wrapped for it.
pub fn in_multiplexer_from(env: &dyn Fn(&str) -> Option<String>) -> bool {
    ["TMUX", "STY", "ZELLIJ"]
        .iter()
        .any(|k| env(k).is_some_and(|v| !v.is_empty()))
}

/// Pure detection against any environment resolver, first match wins:
/// 1. A multiplexer ([`in_multiplexer_from`]): half blocks — the outer
///    terminal's variables leak into its panes, its escapes do not.
/// 2. A `TERM` only the terminal itself sets: `foot*` / `mlterm*` → sixel,
///    `xterm-kitty` / `*ghostty*` → kitty. Checked before the program variables
///    below, which every child shell inherits: foot started from a kitty or
///    WezTerm shell still carries `KITTY_WINDOW_ID` / `WEZTERM_PANE`.
/// 3. Kitty with Unicode placeholders by program: `KITTY_WINDOW_ID`, Ghostty
///    (`TERM_PROGRAM=ghostty`, `GHOSTTY_RESOURCES_DIR`).
/// 4. iTerm2 inline images: iTerm2 (`TERM_PROGRAM=iTerm.app`, `ITERM_SESSION_ID`)
///    and WezTerm (`TERM_PROGRAM=WezTerm`, `WEZTERM_PANE`) — WezTerm speaks kitty
///    graphics but not its Unicode placeholders, which a scrolling transcript needs.
/// 5. Sixel by advertisement: `xterm-256color` with `COLORTERM=sixel`.
/// 6. Half blocks.
pub fn detect_from(env: &dyn Fn(&str) -> Option<String>) -> GraphicsProtocol {
    let set = |k: &str| env(k).is_some_and(|v| !v.is_empty());
    let term = env("TERM").unwrap_or_default();
    let program = env("TERM_PROGRAM").unwrap_or_default();

    if in_multiplexer_from(env) {
        return GraphicsProtocol::HalfBlocks;
    }
    if term.starts_with("foot") || term.starts_with("mlterm") {
        return GraphicsProtocol::Sixel;
    }
    if term == "xterm-kitty" || term.contains("ghostty") {
        return GraphicsProtocol::Kitty;
    }
    if set("KITTY_WINDOW_ID") || program == "ghostty" || set("GHOSTTY_RESOURCES_DIR") {
        return GraphicsProtocol::Kitty;
    }
    if program == "iTerm.app"
        || program == "WezTerm"
        || set("ITERM_SESSION_ID")
        || set("WEZTERM_PANE")
    {
        return GraphicsProtocol::Iterm2;
    }
    if is_sixel_env(env) {
        return GraphicsProtocol::Sixel;
    }
    GraphicsProtocol::HalfBlocks
}

/// Check if the environment matches Sixel terminal conditions.
pub fn is_sixel_env(env: &dyn Fn(&str) -> Option<String>) -> bool {
    let term = env("TERM").unwrap_or_default();
    let colorterm = env("COLORTERM").unwrap_or_default();
    term.starts_with("foot")
        || term.starts_with("mlterm")
        || (term.contains("xterm-256color") && colorterm == "sixel")
}
