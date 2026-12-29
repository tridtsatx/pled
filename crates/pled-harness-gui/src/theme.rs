//! Design tokens, color palettes, typography scale, and GPUI global theme accessor.
//!
//! A [`Theme`] is the baked, fully typed result of resolving a builtin or a theme file: widgets
//! read its plain fields directly, no lookups or parsing at render time. Exactly one baked theme
//! is resident, held in an `Arc` in a GPUI global; a switch builds the next one and swaps it in.
//! UI zoom keeps the unscaled theme beside the scaled one (see `zoom`).

mod builtins;
mod components;
mod dir;
mod doc;
mod error;
mod export;
mod resolve;
mod tokens;
mod val;
mod zed;
mod zoom;

use std::sync::{Arc, LazyLock};

use gpui::{App, BoxShadow, Global, Hsla, Pixels, Rgba, SharedString, point, px};
use pled_harness_render::syntax::TokenKind;

pub use components::{
    ButtonStyle, CardStyle, ChipStyle, CodeBlockStyle, Components, ComposerStyle, DiffStyle,
    InputStyle, MenuStyle, PopoverStyle, SettingsRowStyle, SidebarStyle, SwitchStyle, TabStyle,
    ToastStyle, ToolCardStyle,
};
pub use dir::{MAX_LISTED_THEMES, MAX_THEME_FILE_BYTES, ThemeDir, ThemeListing};
pub use doc::{Meta, ThemeDoc, parse_doc, read_meta, valid_theme_id};
pub use error::{Diagnostic, MAX_DIAGNOSTICS, ThemeError, line_col};
pub use export::export_theme;
pub use resolve::{Resolved, ThemeSource, builtin, resolve};
pub use tokens::{BASE_TOKENS, Token, all_tokens, find_token};
pub use zed::{ImportedTheme, import_zed, slug};
pub use zoom::{ZOOM_DEFAULT, ZOOM_MAX, ZOOM_MIN, ZOOM_STEP, clamp_zoom, step_zoom};

/// Canonical dark built-in theme id (what `gui.theme` stores).
pub const DARK_THEME_ID: &str = pled_harness_types::DEFAULT_GUI_THEME;
/// Canonical light built-in theme id.
pub const LIGHT_THEME_ID: &str = pled_harness_types::LIGHT_GUI_THEME;
/// Embedded UI font family.
pub const DEFAULT_UI_FONT: &str = crate::fonts::UI;
/// Embedded monospace font family.
pub const DEFAULT_MONO_FONT: &str = crate::fonts::MONO;

static FALLBACK_DARK_THEME: LazyLock<Theme> = LazyLock::new(Theme::dark);

/// Counts live [`Theme`] values (clones included) per thread, so tests can prove a theme switch
/// leaves one resident theme behind.
#[cfg(test)]
pub(crate) mod live {
    use std::cell::Cell;

    thread_local! {
        static COUNT: Cell<isize> = const { Cell::new(0) };
    }

    #[derive(Debug)]
    pub struct LiveToken;

    impl LiveToken {
        pub fn new() -> Self {
            COUNT.with(|count| count.set(count.get() + 1));
            Self
        }
    }

    impl Clone for LiveToken {
        fn clone(&self) -> Self {
            Self::new()
        }
    }

    impl Drop for LiveToken {
        fn drop(&mut self) {
            COUNT.with(|count| count.set(count.get() - 1));
        }
    }

    impl PartialEq for LiveToken {
        fn eq(&self, _: &Self) -> bool {
            true
        }
    }

    /// Themes alive on this thread.
    pub fn count() -> isize {
        COUNT.with(Cell::get)
    }
}

/// Theme variant: neutral gray dark or light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

/// Spacing scale anchored on a 4 px grid (with 2 px and 6 px half-steps).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spacing {
    pub s2: Pixels,
    pub s4: Pixels,
    pub s6: Pixels,
    pub s8: Pixels,
    pub s12: Pixels,
    pub s16: Pixels,
    pub s20: Pixels,
    pub s24: Pixels,
    pub s32: Pixels,
    pub s48: Pixels,
}

impl Default for Spacing {
    fn default() -> Self {
        Self {
            s2: px(2.0),
            s4: px(4.0),
            s6: px(6.0),
            s8: px(8.0),
            s12: px(12.0),
            s16: px(16.0),
            s20: px(20.0),
            s24: px(24.0),
            s32: px(32.0),
            s48: px(48.0),
        }
    }
}

impl Spacing {
    /// Every step multiplied by `factor` (the `spacing.density` token).
    pub fn scaled(self, factor: f32) -> Self {
        let scale = |step: Pixels| px(f32::from(step) * factor);
        Self {
            s2: scale(self.s2),
            s4: scale(self.s4),
            s6: scale(self.s6),
            s8: scale(self.s8),
            s12: scale(self.s12),
            s16: scale(self.s16),
            s20: scale(self.s20),
            s24: scale(self.s24),
            s32: scale(self.s32),
            s48: scale(self.s48),
        }
    }
}

/// Square corner radii matching `tokens.css`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Radii {
    pub xs: Pixels,
    pub sm: Pixels,
    pub md: Pixels,
    pub lg: Pixels,
}

impl Default for Radii {
    fn default() -> Self {
        Self {
            xs: px(1.0),
            sm: px(2.0),
            md: px(3.0),
            lg: px(4.0),
        }
    }
}

/// Border and focus-ring widths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Borders {
    /// Ordinary borders and dividers.
    pub thin: Pixels,
    /// Accent bars (quotes, thinking blocks).
    pub thick: Pixels,
    /// Keyboard focus ring.
    pub focus_ring: Pixels,
}

impl Default for Borders {
    fn default() -> Self {
        Self {
            thin: px(1.0),
            thick: px(2.0),
            focus_ring: px(2.0),
        }
    }
}

/// Font families by name; always registered with the text system (embedded or installed).
#[derive(Clone, Debug, PartialEq)]
pub struct FontFamilies {
    pub ui: SharedString,
    pub mono: SharedString,
}

impl Default for FontFamilies {
    fn default() -> Self {
        Self {
            ui: SharedString::new_static(DEFAULT_UI_FONT),
            mono: SharedString::new_static(DEFAULT_MONO_FONT),
        }
    }
}

/// Typography size scale from `tokens.css` (11/12/13/14/16/20 px UI, 12.5 px code).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontSizes {
    pub fs_11: Pixels,
    pub fs_12: Pixels,
    pub fs_13: Pixels,
    pub fs_14: Pixels,
    pub fs_16: Pixels,
    pub fs_20: Pixels,
    pub code: Pixels,
}

impl Default for FontSizes {
    fn default() -> Self {
        Self {
            fs_11: px(11.0),
            fs_12: px(12.0),
            fs_13: px(13.0),
            fs_14: px(14.0),
            fs_16: px(16.0),
            fs_20: px(20.0),
            code: px(12.5),
        }
    }
}

/// Fixed shell and reading layout metrics from `tokens.css`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutMetrics {
    pub row_h: Pixels,
    pub topbar_h: Pixels,
    pub sidebar_w: Pixels,
    pub rail_w: Pixels,
    pub read_w: Pixels,
}

impl Default for LayoutMetrics {
    fn default() -> Self {
        Self {
            row_h: px(28.0),
            topbar_h: px(40.0),
            sidebar_w: px(240.0),
            rail_w: px(340.0),
            read_w: px(780.0),
        }
    }
}

/// Complete design token set registered as a GPUI `Global`.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// Canonical theme id (`"graphite"`, `"pled-light"`, or custom file stem).
    pub id: SharedString,
    /// Display name (`[meta] name` of the file, or the builtin's name).
    pub name: SharedString,
    pub mode: ThemeMode,
    pub bg: Hsla,
    pub bg_side: Hsla,
    pub surface: Hsla,
    pub surface_2: Hsla,
    pub raised: Hsla,
    pub hover: Hsla,
    pub sel: Hsla,
    pub line: Hsla,
    pub line_strong: Hsla,
    pub fg: Hsla,
    pub fg_strong: Hsla,
    pub fg_dim: Hsla,
    pub fg_faint: Hsla,
    pub accent: Hsla,
    pub accent_text: Hsla,
    pub on_accent: Hsla,
    pub accent_soft: Hsla,
    pub accent_line: Hsla,
    pub green: Hsla,
    pub red: Hsla,
    pub yellow: Hsla,
    pub cyan: Hsla,
    pub violet: Hsla,
    pub green_soft: Hsla,
    pub red_soft: Hsla,
    pub yellow_soft: Hsla,
    pub cyan_soft: Hsla,
    pub diff_add: Hsla,
    pub diff_del: Hsla,
    pub diff_add_word: Hsla,
    pub diff_del_word: Hsla,
    pub hatch: Hsla,
    pub focus: Hsla,
    pub scrim: Hsla,
    pub shadow_pop: BoxShadow,
    pub shadow_modal: BoxShadow,
    pub spacing: Spacing,
    pub radii: Radii,
    pub borders: Borders,
    pub fonts: FontFamilies,
    pub font_sizes: FontSizes,
    pub layout: LayoutMetrics,
    /// Per-component styles, derived from the tokens above unless the theme pins them.
    pub components: Components,
    #[cfg(test)]
    pub(crate) live: live::LiveToken,
}

/// The one resident baked theme, shared by reference with every widget.
struct ThemeGlobal(Arc<Theme>);

impl Global for ThemeGlobal {}

impl ThemeGlobal {
    /// Swaps in `theme`; the previous one is freed as soon as the last reader lets go.
    fn replace(&mut self, theme: Theme) {
        self.0 = Arc::new(theme);
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

impl Theme {
    /// Registers the builtin theme for `mode` in GPUI's global state unless one is installed
    /// already (a second panel must not undo the theme or zoom the first one set up).
    pub fn init(mode: ThemeMode, cx: &mut App) {
        if !cx.has_global::<ThemeGlobal>() {
            Self::install(Self::for_mode(mode), cx);
        }
    }

    /// Switches the global theme to the builtin for `mode`.
    pub fn set_mode(mode: ThemeMode, cx: &mut App) {
        Self::install(Self::for_mode(mode), cx);
    }

    /// Makes `theme` the one resident theme (the previous one is dropped) and repaints every window.
    pub fn install(theme: Theme, cx: &mut App) {
        let zoom = Self::zoom_percent(cx);
        let base = Arc::new(theme);
        // At 100% the base and the active theme are one allocation.
        let active = if zoom == ZOOM_DEFAULT {
            base.clone()
        } else {
            Arc::new(base.zoomed(zoom))
        };
        cx.set_global(zoom::BaseTheme(base));
        if cx.has_global::<ThemeGlobal>() {
            cx.global_mut::<ThemeGlobal>().0 = active;
        } else {
            cx.set_global(ThemeGlobal(active));
        }
        cx.refresh_windows();
    }

    /// Returns the neutral dark or light theme for `mode`.
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }

    /// Maps lexer token kinds to colors consistent with the mockup code view.
    pub fn syntax_color(&self, kind: TokenKind) -> Hsla {
        match kind {
            TokenKind::Keyword => self.violet,
            TokenKind::String => self.green,
            TokenKind::Number => self.yellow,
            TokenKind::Type => self.cyan,
            TokenKind::Function => self.fg_strong,
            TokenKind::Comment => self.fg_dim,
            TokenKind::Operator => self.fg_dim,
        }
    }

    /// Focus ring shadow without altering layout bounds.
    pub fn focus_ring_shadow(&self) -> BoxShadow {
        BoxShadow {
            color: self.focus.opacity(0.65),
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(0.0),
            spread_radius: self.borders.focus_ring,
            inset: false,
        }
    }

    /// Thin scrollbar thumb color, brighter while hovered or dragged.
    pub fn scrollbar_thumb(&self, active: bool) -> Hsla {
        if active {
            self.fg_faint.opacity(0.72)
        } else {
            self.line_strong.opacity(0.85)
        }
    }
}

/// Extension trait providing `cx.theme()` across `App` and dereferencing contexts.
pub trait ActiveTheme {
    fn theme(&self) -> &Theme;
}

impl ActiveTheme for App {
    fn theme(&self) -> &Theme {
        self.try_global::<ThemeGlobal>()
            .map_or(&*FALLBACK_DARK_THEME, |global| &*global.0)
    }
}

/// Extension helper to read `&Theme` when holding only `&Window` isn't enough; pass `cx`.
pub fn active_theme(cx: &App) -> &Theme {
    cx.theme()
}

/// Constructs an `Hsla` color from 8-bit RGB channels and `0.0..=1.0` alpha.
pub fn rgba_u8(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: a.clamp(0.0, 1.0),
    }
    .into()
}

/// Linearly interpolates `base` toward `tint` by `factor` (clamped to `0.0..=1.0`) in RGBA space.
pub fn mix(base: Hsla, tint: Hsla, factor: f32) -> Hsla {
    let t = factor.clamp(0.0, 1.0);
    let a: Rgba = base.into();
    let b: Rgba = tint.into();
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
    .into()
}

/// Parses `#rgb`, `#rrggbb`, or `#rrggbbaa` hex literals into `Hsla`.
pub fn parse_hex_color(input: &str) -> Option<Hsla> {
    let hex = input.trim().strip_prefix('#')?;
    if !hex.is_ascii() {
        return None;
    }
    match hex.len() {
        3 => {
            let r = parse_nibble(hex.as_bytes()[0])?;
            let g = parse_nibble(hex.as_bytes()[1])?;
            let b = parse_nibble(hex.as_bytes()[2])?;
            Some(rgba_u8(r * 17, g * 17, b * 17, 1.0))
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(rgba_u8(r, g, b, 1.0))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(rgba_u8(r, g, b, f32::from(a) / 255.0))
        }
        _ => None,
    }
}

fn parse_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Ensures active focus-visible outlines share a uniform style helper.
pub fn focus_visible_border(cx: &App, corner_radius: Pixels) -> Hsla {
    let _ = corner_radius;
    cx.theme().focus
}

/// Returns a subtle overlay tint for hovered accent surfaces in the current theme.
pub fn accent_hover_fill(cx: &App) -> Hsla {
    let theme = cx.theme();
    match theme.mode {
        ThemeMode::Dark => mix(theme.accent, theme.fg_strong, 0.14),
        ThemeMode::Light => mix(theme.accent, theme.on_accent, 0.08),
    }
}

/// Returns window viewport helper reference check used across widgets.
pub fn spacing_multiple(theme: &Theme, steps: f32) -> Pixels {
    px(f32::from(theme.spacing.s4) * steps)
}

#[cfg(test)]
#[path = "theme_tests.rs"]
mod theme_tests;
