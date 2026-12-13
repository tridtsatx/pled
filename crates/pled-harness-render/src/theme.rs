//! ANSI-16 palette and glyph table (spec §13, mockup CSS vars). Colour is never the
//! only carrier of meaning: every status has a glyph too.

use ratatui::style::{Color, Modifier, Style};

use crate::color::{GREY_ROLES, NAMED_ROLES};
pub use crate::color::{ansi_grey, ansi_hue, parse_color, rgb_to_ansi16};
pub use crate::glyphs::Glyphs;
pub use crate::palettes::{Palette, builtin_palettes, find_builtin};
use crate::theme_derive::{derive_border, derive_surface, relative_luminance};

pub use crate::bash::BashRole;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    pub fg: Style,
    pub dim: Style,
    pub faint: Style,
    pub accent: Style,
    pub green: Style,
    pub cyan: Style,
    pub red: Style,
    pub violet: Style,
    pub yellow: Style,
    pub bold: Style,
    pub selected_bg: Style,
    pub user_bar: Style,
    pub bash_command: Style,
    pub bash_flag: Style,
    pub bash_string: Style,
    pub bash_operator: Style,
    pub bash_variable: Style,
    pub bash_arg: Style,
    /// Background of a full-width band (the user-message plaque). Explicit
    /// in graphite and titanium; derived from `selected_bg` pulled towards
    /// `faint` for a palette without one, so a selection painted over a band
    /// stays visible. Empty under ANSI-16 and mono: there is no band, and the
    /// bar plus the bold text carry the plaque.
    pub surface: Style,
    /// Foreground of frames and borders (the prompt rules, tool cards, menus,
    /// overlays). Derived between `faint` and `dim` when not explicit.
    pub border: Style,
    /// Solid background of overlays, popups, menus, pickers and toasts, so a
    /// translucent terminal background never shows through them. Derived
    /// from `selected_bg` moved away from the text (darker on a dark
    /// palette, lighter on a light one), so a selected row stays visible on
    /// it. Empty under ANSI-16 and mono: overlays keep the terminal's own
    /// background, as before.
    pub panel: Style,
    /// Background of a tool card while the call runs. Derived as the neutral
    /// card (halfway between `panel` and `selected_bg`) tinted a little
    /// towards `accent`, the running colour. Empty under ANSI-16 and mono;
    /// the status glyph and its colour carry the state there.
    pub tool_pending_bg: Style,
    /// Background of a finished tool card: derived as the card tinted a
    /// little towards `green`. Empty under ANSI-16 and mono.
    pub tool_success_bg: Style,
    /// Background of a failed tool card: derived as the card tinted towards
    /// `red`, the strongest of the three tints. Empty under ANSI-16 and mono.
    pub tool_error_bg: Style,
    /// Band behind an added diff row: derived as `selected_bg` washed an
    /// eighth of the way towards `green`. Empty under ANSI-16 and mono, where
    /// the sign and the text colour carry the row.
    pub diff_added_bg: Style,
    /// Band behind a removed diff row (`selected_bg` towards `red`). Empty
    /// under ANSI-16 and mono.
    pub diff_removed_bg: Style,
    /// Foreground drawn on an `accent` or `yellow` chip background (a key
    /// cap, a mode chip). Derived as near-black or near-white, whichever
    /// contrasts with `accent`; black under ANSI-16, where the chip is a
    /// named colour; none under mono, where chips reverse instead.
    pub on_accent: Style,
}

/// Badge foregrounds: not pure black/white, which glare on most palettes.
const BADGE_DARK: Color = Color::Rgb(0x16, 0x16, 0x16);
const BADGE_LIGHT: Color = Color::Rgb(0xf6, 0xf6, 0xf4);

/// Detects `COLORTERM` (`truecolor`/`24bit`) or `PLED_COLOR=ansi|truecolor`.
pub fn detect_truecolor() -> bool {
    let forced = std::env::var("PLED_COLOR").ok();
    match forced.as_deref() {
        Some("ansi") => false,
        Some("truecolor") | Some("24bit") => true,
        _ => std::env::var("COLORTERM")
            .map(|v| {
                let v = v.to_ascii_lowercase();
                v.contains("truecolor") || v.contains("24bit")
            })
            .unwrap_or(false),
    }
}

/// How much colour the terminal can show; renderers degrade in steps: RGB +
/// background bands under `Truecolor` → ANSI-16 foregrounds → glyphs only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorMode {
    /// `COLORTERM`/`PLED_COLOR` = `truecolor`/`24bit`.
    #[default]
    Truecolor,
    /// ANSI-16 only (`ui.color = ansi`, `PLED_COLOR=ansi`, no truecolor).
    Ansi,
    /// No colour (`PLED_COLOR=mono` or a non-empty `NO_COLOR`).
    Mono,
}

impl ColorMode {
    pub fn detect() -> Self {
        match std::env::var("PLED_COLOR").ok().as_deref() {
            Some("mono") => Self::Mono,
            Some("ansi") => Self::Ansi,
            Some("truecolor") | Some("24bit") => Self::Truecolor,
            _ if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) => Self::Mono,
            _ if detect_truecolor() => Self::Truecolor,
            _ => Self::Ansi,
        }
    }

    pub fn from_setting(setting: &str, detected: Self) -> Self {
        match setting.trim().to_ascii_lowercase().as_str() {
            "ansi" => Self::Ansi,
            "truecolor" | "24bit" => Self::Truecolor,
            "mono" => Self::Mono,
            _ => detected,
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        if detect_truecolor() {
            Self::truecolor()
        } else {
            Self::ansi()
        }
    }
}

impl Theme {
    /// Build a `Theme` from a `Palette`. Missing keys fall back to the defaults
    /// for that role. When `truecolor` is false, RGB hex colors are mapped to
    /// the nearest ANSI-16 color.
    pub fn from_palette(p: &Palette, truecolor: bool) -> Self {
        let base = if truecolor {
            Self::truecolor()
        } else {
            Self::ansi()
        };
        Self::over(p, truecolor, base)
    }

    /// `p`'s roles laid over `base`, which fills the roles `p` leaves out.
    fn over(p: &Palette, truecolor: bool, base: Self) -> Self {
        // Under ANSI-16 a role's meaning picks its colour (see `NAMED_ROLES`,
        // `GREY_ROLES`): the hexes the fixed roles use, so a syntax role in
        // the same hex lands on the same colour.
        let fixed: Vec<((u8, u8, u8), Color)> = NAMED_ROLES
            .iter()
            .filter_map(|(role, ansi)| match parse_color(p.colors.get(*role)?)? {
                Color::Rgb(r, g, b) => Some(((r, g, b), *ansi)),
                _ => None,
            })
            .collect();
        let resolve = |key: &str| -> Option<Color> {
            let raw = p.colors.get(key)?;
            let parsed = parse_color(raw)?;
            if truecolor {
                return Some(parsed);
            }
            let Color::Rgb(r, g, b) = parsed else {
                // A named or indexed colour is already an ANSI choice.
                return Some(parsed);
            };
            if GREY_ROLES.contains(&key) {
                // `None` keeps `Theme::ansi()`'s grey ladder for the role.
                return None;
            }
            let named = NAMED_ROLES.iter().find(|(role, _)| *role == key);
            let shared = fixed.iter().find(|(rgb, _)| *rgb == (r, g, b));
            Some(match (named, shared) {
                (Some((_, ansi)), _) | (None, Some((_, ansi))) => *ansi,
                (None, None) => ansi_hue(r, g, b),
            })
        };

        let fg = resolve("fg")
            .map(|c| Style::default().fg(c))
            .unwrap_or(base.fg);
        let dim = resolve("dim")
            .map(|c| Style::default().fg(c))
            .unwrap_or(base.dim);
        let faint = resolve("faint")
            .map(|c| Style::default().fg(c))
            .unwrap_or(base.faint);
        let accent = resolve("accent")
            .map(|c| Style::default().fg(c))
            .unwrap_or(base.accent);
        let green = resolve("green")
            .map(|c| Style::default().fg(c))
            .unwrap_or(base.green);
        let cyan = resolve("cyan")
            .map(|c| Style::default().fg(c))
            .unwrap_or(base.cyan);
        let red = resolve("red")
            .map(|c| Style::default().fg(c))
            .unwrap_or(base.red);
        let violet = resolve("violet")
            .map(|c| Style::default().fg(c))
            .unwrap_or(base.violet);
        let yellow = resolve("yellow")
            .map(|c| Style::default().fg(c))
            .unwrap_or(base.yellow);
        let bold = resolve("bold")
            .map(|c| Style::default().fg(c).add_modifier(Modifier::BOLD))
            .unwrap_or(base.bold);
        let selected_bg = resolve("selected_bg")
            .map(|c| {
                if !truecolor && c == Color::Black {
                    Style::default()
                        .bg(Color::Black)
                        .add_modifier(Modifier::REVERSED)
                } else {
                    Style::default().bg(c)
                }
            })
            .unwrap_or(base.selected_bg);
        let user_bar = resolve("user_bar")
            .map(|c| Style::default().fg(c))
            .unwrap_or(base.user_bar);
        let bash_command = resolve("bash_command")
            .or_else(|| resolve("command"))
            .map(|c| Style::default().fg(c).add_modifier(Modifier::BOLD))
            .unwrap_or(base.bash_command);
        let bash_flag = resolve("bash_flag")
            .or_else(|| resolve("flag"))
            .map(|c| Style::default().fg(c))
            .unwrap_or(base.bash_flag);
        let bash_string = resolve("bash_string")
            .or_else(|| resolve("string"))
            .map(|c| Style::default().fg(c))
            .unwrap_or(base.bash_string);
        let bash_operator = resolve("bash_operator")
            .or_else(|| resolve("operator"))
            .map(|c| Style::default().fg(c))
            .unwrap_or(base.bash_operator);
        let bash_variable = resolve("bash_variable")
            .or_else(|| resolve("variable"))
            .map(|c| Style::default().fg(c))
            .unwrap_or(base.bash_variable);
        let bash_arg = resolve("bash_arg")
            .or_else(|| resolve("argument"))
            .map(|c| Style::default().fg(c))
            .unwrap_or(base.bash_arg);
        let surface = resolve("surface")
            .map(|c| Style::default().bg(c))
            .unwrap_or_else(|| derive_surface(selected_bg, faint));
        let border = resolve("border")
            .map(|c| Style::default().fg(c))
            .unwrap_or_else(|| derive_border(faint, dim));
        // Under ANSI-16 the chip is a named colour and black reads on all of
        // them; in RGB the text takes whichever extreme contrasts more.
        let on_accent = resolve("on_accent")
            .map(|c| Style::default().fg(c))
            .unwrap_or_else(|| match accent.fg {
                Some(Color::Rgb(r, g, b)) if truecolor => Style::default().fg(contrast_fg(r, g, b)),
                _ => base.on_accent,
            });

        let mut theme = Self {
            fg,
            dim,
            faint,
            accent,
            green,
            cyan,
            red,
            violet,
            yellow,
            bold,
            selected_bg,
            user_bar,
            bash_command,
            bash_flag,
            bash_string,
            bash_operator,
            bash_variable,
            bash_arg,
            surface,
            border,
            on_accent,
            // Only the backgrounds, which `derive_backgrounds` sets next.
            ..Self::mono()
        };
        theme.derive_backgrounds(p.light, resolve);
        theme
    }

    /// A badge (plaque) in `tone`: the tone's colour as the background under a
    /// contrasting bold foreground. The fallback follows the colour itself, so
    /// a palette mixing RGB and named colours still degrades per badge: RGB →
    /// background band; a named or indexed colour (ANSI-16) →
    /// `REVERSED|BOLD`, which lets the terminal pick the contrast; no colour
    /// (mono) → bold only, the glyph and the text are the marker.
    pub fn badge(&self, tone: Style) -> Style {
        let bold = Style::default().add_modifier(Modifier::BOLD);
        match tone.fg {
            Some(Color::Rgb(r, g, b)) => bold.bg(Color::Rgb(r, g, b)).fg(contrast_fg(r, g, b)),
            None | Some(Color::Reset) => bold,
            Some(c) => bold.fg(c).add_modifier(Modifier::REVERSED),
        }
    }

    /// A selected chip (search category, thinking level): `on_accent` ink
    /// on the accent, bold. Mono has no accent colour: reversed video
    /// carries the chip there.
    pub fn accent_chip(&self) -> Style {
        match self.accent.fg {
            Some(accent) => self.on_accent.bg(accent).add_modifier(Modifier::BOLD),
            None => Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD),
        }
    }

    /// Style for a semantic bash role.
    pub fn bash_style(&self, role: BashRole) -> Style {
        match role {
            BashRole::Command => self.bash_command,
            BashRole::Flag => self.bash_flag,
            BashRole::String => self.bash_string,
            BashRole::Operator => self.bash_operator,
            BashRole::Variable => self.bash_variable,
            BashRole::Argument => self.bash_arg,
        }
    }

    /// The default palette (graphite) in RGB. Terminals whose ANSI-16
    /// palette is monochrome still get colour this way. Graphite spells out
    /// every role, so nothing falls through to the `mono` base.
    pub fn truecolor() -> Self {
        Self::over(crate::palettes::default_palette(), true, Self::mono())
    }

    /// Plain ANSI-16 palette.
    pub fn ansi() -> Self {
        Self {
            fg: Style::default(),
            dim: Style::default().fg(Color::Gray),
            faint: Style::default().fg(Color::DarkGray),
            accent: Style::default().fg(Color::Yellow),
            green: Style::default().fg(Color::Green),
            cyan: Style::default().fg(Color::Cyan),
            red: Style::default().fg(Color::Red),
            violet: Style::default().fg(Color::Magenta),
            yellow: Style::default().fg(Color::Yellow),
            bold: Style::default().add_modifier(Modifier::BOLD),
            selected_bg: Style::default()
                .bg(Color::Black)
                .add_modifier(Modifier::REVERSED),
            user_bar: Style::default().fg(Color::Cyan),
            bash_command: Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
            bash_flag: Style::default().fg(Color::Magenta),
            bash_string: Style::default().fg(Color::Green),
            bash_operator: Style::default().fg(Color::Yellow),
            bash_variable: Style::default().fg(Color::Yellow),
            bash_arg: Style::default(),
            surface: Style::default(),
            border: Style::default().fg(Color::DarkGray),
            panel: Style::default(),
            tool_pending_bg: Style::default(),
            tool_success_bg: Style::default(),
            tool_error_bg: Style::default(),
            diff_added_bg: Style::default(),
            diff_removed_bg: Style::default(),
            on_accent: Style::default().fg(Color::Black),
        }
    }

    pub fn mono() -> Self {
        Self {
            fg: Style::default(),
            dim: Style::default(),
            faint: Style::default(),
            accent: Style::default(),
            green: Style::default(),
            cyan: Style::default(),
            red: Style::default(),
            violet: Style::default(),
            yellow: Style::default(),
            bold: Style::default().add_modifier(Modifier::BOLD),
            selected_bg: Style::default().add_modifier(Modifier::REVERSED),
            user_bar: Style::default(),
            bash_command: Style::default().add_modifier(Modifier::BOLD),
            bash_flag: Style::default(),
            bash_string: Style::default(),
            bash_operator: Style::default(),
            bash_variable: Style::default(),
            bash_arg: Style::default(),
            surface: Style::default(),
            border: Style::default(),
            panel: Style::default(),
            tool_pending_bg: Style::default(),
            tool_success_bg: Style::default(),
            tool_error_bg: Style::default(),
            diff_added_bg: Style::default(),
            diff_removed_bg: Style::default(),
            on_accent: Style::default(),
        }
    }
}

/// Near-black or near-white, whichever has the higher WCAG contrast ratio
/// against `(r, g, b)`.
fn contrast_fg(r: u8, g: u8, b: u8) -> Color {
    let l = relative_luminance(r, g, b);
    // Against black the ratio is (l + 0.05) / 0.05, against white
    // 1.05 / (l + 0.05); black wins when the first is larger.
    if (l + 0.05) * (l + 0.05) > 0.05 * 1.05 {
        BADGE_DARK
    } else {
        BADGE_LIGHT
    }
}

#[cfg(test)]
#[path = "theme_tests.rs"]
mod theme_tests;
