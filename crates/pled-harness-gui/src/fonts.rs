//! Embedded fonts. On Linux the platform text system is built without system fonts
//! (`gpui_platform/no-system-fonts`), so these are the only fonts the app can draw with —
//! plus (Linux) the system's color emoji font, loaded once at startup when one is installed,
//! so emoji in model replies do not render as tofu. On macOS the text system is CoreText
//! (`font-kit`) and falls back to Apple Color Emoji on its own; on Windows it is DirectWrite
//! and falls back to Segoe UI Emoji.

use std::borrow::Cow;
#[cfg(not(any(target_os = "macos", windows)))]
use std::path::Path;
use std::path::PathBuf;

use gpui::{App, Global};

pub const UI: &str = "IBM Plex Sans";
pub const MONO: &str = "JetBrains Mono";

/// The embedded faces, each with the family it belongs to.
const FILES: [(&str, &[u8]); 5] = [
    (
        UI,
        include_bytes!("../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"),
    ),
    (
        UI,
        include_bytes!("../assets/fonts/ibm-plex-sans/IBMPlexSans-Italic.ttf"),
    ),
    (
        UI,
        include_bytes!("../assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf"),
    ),
    (
        MONO,
        include_bytes!("../assets/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf"),
    ),
    (
        MONO,
        include_bytes!("../assets/fonts/jetbrains-mono/JetBrainsMono-SemiBold.ttf"),
    ),
];

/// Where distributions install a color emoji font, relative to a fonts root.
#[cfg(not(any(target_os = "macos", windows)))]
const EMOJI_FONTS: [&str; 6] = [
    "noto/NotoColorEmoji.ttf",
    "truetype/noto/NotoColorEmoji.ttf",
    "google-noto-emoji/NotoColorEmoji.ttf",
    "noto-emoji/NotoColorEmoji.ttf",
    "TTF/NotoColorEmoji.ttf",
    "twemoji/Twemoji.ttf",
];

/// An emoji font larger than this is not loaded (memory budget; Noto Color
/// Emoji is about 10 MB).
#[cfg(not(any(target_os = "macos", windows)))]
const EMOJI_FONT_MAX_BYTES: u64 = 24 * 1024 * 1024;

/// Set once the fonts are in the text system, so a second panel (or window) adds nothing.
struct FontsRegistered;

impl Global for FontsRegistered {}

/// What [`register`] still has to add to a text system that already knows the `installed` families.
#[derive(Debug, PartialEq, Eq)]
struct Missing {
    /// Faces of the families Pled Harness draws with that the text system lacks.
    faces: Vec<&'static [u8]>,
    /// No emoji family is installed, so the system emoji font is worth loading.
    emoji: bool,
}

/// A family the text system already has is left alone: a host that embeds Pled Harness keeps the
/// faces it resolves its own text with (a second copy of the same family can win lookups).
fn missing(installed: &[String]) -> Missing {
    let has = |family: &str| installed.iter().any(|name| name == family);
    Missing {
        faces: FILES
            .iter()
            .filter(|(family, _)| !has(family))
            .map(|(_, bytes)| *bytes)
            .collect(),
        emoji: !installed.iter().any(|name| name.contains("Emoji")),
    }
}

/// Registers the embedded fonts, once per app, skipping families the text system already has.
/// Registering never changes which font is the default: that is chosen by the text styles.
pub fn register(cx: &mut App) {
    if cx.has_global::<FontsRegistered>() {
        return;
    }
    cx.set_global(FontsRegistered);
    let text = cx.text_system();
    let missing = missing(&text.all_font_names());
    if !missing.faces.is_empty()
        && let Err(error) = text.add_fonts(missing.faces.into_iter().map(Cow::Borrowed).collect())
    {
        // Embedded, known-good files: a failure here means a broken build, text shows as tofu.
        log::error!("failed to register fonts: {error:#}");
    }
    if missing.emoji
        && let Some(path) = emoji_font_path()
        && let Err(error) = text.add_font_file(&path)
    {
        log::warn!("emoji font {} unreadable: {error:#}", path.display());
    }
}

/// Search `$XDG_DATA_HOME/fonts`, `~/.local/share/fonts`, then the system roots.
#[cfg(not(any(target_os = "macos", windows)))]
fn font_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(data) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        roots.push(PathBuf::from(data).join("fonts"));
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        roots.push(PathBuf::from(home).join(".local/share/fonts"));
    }
    roots.push(PathBuf::from("/usr/local/share/fonts"));
    roots.push(PathBuf::from("/usr/share/fonts"));
    roots
}

/// The first installed emoji font under `roots`, if any fits the budget.
#[cfg(not(any(target_os = "macos", windows)))]
pub fn find_emoji_font(roots: &[PathBuf]) -> Option<PathBuf> {
    roots
        .iter()
        .flat_map(|root| EMOJI_FONTS.iter().map(move |rel| root.join(rel)))
        .find(|path| fits_budget(path))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn fits_budget(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= EMOJI_FONT_MAX_BYTES)
}

// macOS: CoreText falls back to Apple Color Emoji by itself, and that .ttc is ~180 MB,
// far over the budget; Windows: DirectWrite falls back to Segoe UI Emoji (a .ttf in the
// system font collection, not a file to re-register). Neither has anything to load.
#[cfg(any(target_os = "macos", windows))]
fn emoji_font_path() -> Option<PathBuf> {
    None
}

#[cfg(not(any(target_os = "macos", windows)))]
fn emoji_font_path() -> Option<PathBuf> {
    find_emoji_font(&font_roots())
}

#[cfg(test)]
#[path = "fonts_tests.rs"]
mod fonts_tests;
