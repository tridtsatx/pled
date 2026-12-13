//! The token registry: every themable value with its file path, kind and one-line documentation.
//!
//! The registry drives the three load-time jobs (parsing a theme file, warning about unknown keys,
//! exporting a commented theme). It is never consulted while rendering: widgets read the plain
//! typed fields of the baked [`Theme`].

use super::Theme;
use super::val::{KColor, KFont, KNum, KPx, Kind, Val, ValKind};

/// One themable value.
pub struct Token {
    /// Dotted path inside the theme file, e.g. `colors.bg` or `components.button.radius`.
    pub path: &'static str,
    pub kind: Kind,
    /// One-line description written above the key by the exporter.
    pub doc: &'static str,
    pub get: fn(&Theme) -> Val,
    pub set: fn(&mut Theme, Val),
    /// Component tokens only: the value derived from the base tokens when the theme sets nothing.
    pub default: Option<fn(&Theme) -> Val>,
    /// Applied after every other token (the spacing density scales the final steps).
    pub late: bool,
    /// Accepted range for [`Kind::Num`] tokens.
    pub range: Option<(f32, f32)>,
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.path)
    }
}

impl Token {
    /// The section (table path) the token lives in: everything before the last dot.
    pub fn section(&self) -> &'static str {
        self.path
            .rsplit_once('.')
            .map_or("", |(section, _)| section)
    }

    /// The key inside its section.
    pub fn key(&self) -> &'static str {
        self.path.rsplit_once('.').map_or(self.path, |(_, key)| key)
    }
}

macro_rules! token {
    ($path:literal, $marker:ty, $doc:literal, $($field:ident).+) => {
        Token {
            path: $path,
            kind: <$marker as ValKind>::KIND,
            doc: $doc,
            get: |t| <$marker as ValKind>::wrap(&t.$($field).+),
            set: |t, v| {
                if let Some(value) = <$marker as ValKind>::unwrap(v) {
                    t.$($field).+ = value;
                }
            },
            default: None,
            late: false,
            range: None,
        }
    };
}

/// Plain tokens in file order. Component tokens live in [`super::components::COMPONENT_TOKENS`].
pub static BASE_TOKENS: &[Token] = &[
    // colors
    token!("colors.bg", KColor, "Window and main pane background.", bg),
    token!(
        "colors.bg_side",
        KColor,
        "Sidebar, code block and diff body background.",
        bg_side
    ),
    token!(
        "colors.surface",
        KColor,
        "Cards, headers and keycaps.",
        surface
    ),
    token!(
        "colors.surface_2",
        KColor,
        "Inputs, the composer and nested panels.",
        surface_2
    ),
    token!(
        "colors.raised",
        KColor,
        "Popovers, menus and toasts.",
        raised
    ),
    token!("colors.hover", KColor, "Hovered row or control.", hover),
    token!("colors.sel", KColor, "Selected or pressed row.", sel),
    token!(
        "colors.line",
        KColor,
        "Hairline dividers and quiet borders.",
        line
    ),
    token!(
        "colors.line_strong",
        KColor,
        "Control borders and emphasized dividers.",
        line_strong
    ),
    token!("colors.fg", KColor, "Body text.", fg),
    token!(
        "colors.fg_strong",
        KColor,
        "Headings and emphasized text.",
        fg_strong
    ),
    token!("colors.fg_dim", KColor, "Secondary text and icons.", fg_dim),
    token!(
        "colors.fg_faint",
        KColor,
        "Placeholders and the faintest text.",
        fg_faint
    ),
    token!(
        "colors.accent",
        KColor,
        "Primary button fill, switch track, selection accent.",
        accent
    ),
    token!(
        "colors.accent_text",
        KColor,
        "Accent-colored text and links.",
        accent_text
    ),
    token!(
        "colors.on_accent",
        KColor,
        "Text and icons drawn on the accent color.",
        on_accent
    ),
    token!(
        "colors.accent_soft",
        KColor,
        "Translucent accent tint behind accent chips.",
        accent_soft
    ),
    token!(
        "colors.accent_line",
        KColor,
        "Translucent accent border of accent chips.",
        accent_line
    ),
    token!("colors.green", KColor, "Success; strings in code.", green),
    token!("colors.red", KColor, "Errors and destructive actions.", red),
    token!(
        "colors.yellow",
        KColor,
        "Warnings; numbers in code.",
        yellow
    ),
    token!("colors.cyan", KColor, "Information; types in code.", cyan),
    token!("colors.violet", KColor, "Keywords in code.", violet),
    token!(
        "colors.green_soft",
        KColor,
        "Translucent green tint.",
        green_soft
    ),
    token!("colors.red_soft", KColor, "Translucent red tint.", red_soft),
    token!(
        "colors.yellow_soft",
        KColor,
        "Translucent yellow tint.",
        yellow_soft
    ),
    token!(
        "colors.cyan_soft",
        KColor,
        "Translucent cyan tint.",
        cyan_soft
    ),
    token!(
        "colors.diff_add",
        KColor,
        "Added line background in diffs.",
        diff_add
    ),
    token!(
        "colors.diff_del",
        KColor,
        "Removed line background in diffs.",
        diff_del
    ),
    token!(
        "colors.diff_add_word",
        KColor,
        "Changed words inside an added line.",
        diff_add_word
    ),
    token!(
        "colors.diff_del_word",
        KColor,
        "Changed words inside a removed line.",
        diff_del_word
    ),
    token!(
        "colors.hatch",
        KColor,
        "Filler stripes opposite an added or removed block.",
        hatch
    ),
    token!("colors.focus", KColor, "Keyboard focus ring.", focus),
    token!("colors.scrim", KColor, "Dim layer behind dialogs.", scrim),
    // shape
    token!(
        "shape.radius_xs",
        KPx,
        "Smallest corner radius (knobs, progress bars).",
        radii.xs
    ),
    token!(
        "shape.radius_sm",
        KPx,
        "Small corner radius (rows, chips, inputs).",
        radii.sm
    ),
    token!(
        "shape.radius_md",
        KPx,
        "Medium corner radius (buttons, cards, the composer).",
        radii.md
    ),
    token!(
        "shape.radius_lg",
        KPx,
        "Large corner radius (popovers).",
        radii.lg
    ),
    token!(
        "shape.border_thin",
        KPx,
        "Width of ordinary borders and dividers.",
        borders.thin
    ),
    token!(
        "shape.border_thick",
        KPx,
        "Width of accent bars (quotes, thinking blocks).",
        borders.thick
    ),
    token!(
        "shape.focus_ring",
        KPx,
        "Width of the keyboard focus ring.",
        borders.focus_ring
    ),
    // spacing
    token!("spacing.s2", KPx, "Spacing step 2.", spacing.s2),
    token!("spacing.s4", KPx, "Spacing step 4.", spacing.s4),
    token!("spacing.s6", KPx, "Spacing step 6.", spacing.s6),
    token!("spacing.s8", KPx, "Spacing step 8.", spacing.s8),
    token!("spacing.s12", KPx, "Spacing step 12.", spacing.s12),
    token!("spacing.s16", KPx, "Spacing step 16.", spacing.s16),
    token!("spacing.s20", KPx, "Spacing step 20.", spacing.s20),
    token!("spacing.s24", KPx, "Spacing step 24.", spacing.s24),
    token!("spacing.s32", KPx, "Spacing step 32.", spacing.s32),
    token!("spacing.s48", KPx, "Spacing step 48.", spacing.s48),
    Token {
        path: "spacing.density",
        kind: Kind::Num,
        doc: "Multiplies every spacing step above (1 = as written, 1.25 = roomier, 0.85 = denser).",
        get: |_| Val::Num(1.0),
        set: |t, v| {
            if let Some(factor) = KNum::unwrap(v) {
                t.spacing = t.spacing.scaled(factor);
            }
        },
        default: None,
        late: true,
        range: Some((0.25, 4.0)),
    },
    // typography
    token!(
        "typography.ui",
        KFont,
        "UI font family; must be an embedded or installed family.",
        fonts.ui
    ),
    token!(
        "typography.mono",
        KFont,
        "Monospace font family; must be an embedded or installed family.",
        fonts.mono
    ),
    token!(
        "typography.fs_11",
        KPx,
        "Smallest text size (captions, keycaps).",
        font_sizes.fs_11
    ),
    token!(
        "typography.fs_12",
        KPx,
        "Small text size (descriptions, controls).",
        font_sizes.fs_12
    ),
    token!(
        "typography.fs_13",
        KPx,
        "Body text size (labels, rows).",
        font_sizes.fs_13
    ),
    token!(
        "typography.fs_14",
        KPx,
        "Large body text size.",
        font_sizes.fs_14
    ),
    token!(
        "typography.fs_16",
        KPx,
        "Heading text size.",
        font_sizes.fs_16
    ),
    token!(
        "typography.fs_20",
        KPx,
        "Title text size.",
        font_sizes.fs_20
    ),
    token!(
        "typography.code",
        KPx,
        "Code and diff text size.",
        font_sizes.code
    ),
    // layout
    token!(
        "layout.row_h",
        KPx,
        "Height of rows and standard controls.",
        layout.row_h
    ),
    token!(
        "layout.topbar_h",
        KPx,
        "Height of the top bar.",
        layout.topbar_h
    ),
    token!(
        "layout.sidebar_w",
        KPx,
        "Width of the sidebar.",
        layout.sidebar_w
    ),
    token!(
        "layout.rail_w",
        KPx,
        "Default width of the activity rail.",
        layout.rail_w
    ),
    token!(
        "layout.read_w",
        KPx,
        "Maximum width of the transcript column.",
        layout.read_w
    ),
    // shadows
    token!(
        "shadows.pop.color",
        KColor,
        "Popover and menu shadow color.",
        shadow_pop.color
    ),
    token!(
        "shadows.pop.x",
        KPx,
        "Popover shadow horizontal offset.",
        shadow_pop.offset.x
    ),
    token!(
        "shadows.pop.y",
        KPx,
        "Popover shadow vertical offset.",
        shadow_pop.offset.y
    ),
    token!(
        "shadows.pop.blur",
        KPx,
        "Popover shadow blur radius.",
        shadow_pop.blur_radius
    ),
    token!(
        "shadows.pop.spread",
        KPx,
        "Popover shadow spread.",
        shadow_pop.spread_radius
    ),
    token!(
        "shadows.modal.color",
        KColor,
        "Dialog shadow color.",
        shadow_modal.color
    ),
    token!(
        "shadows.modal.x",
        KPx,
        "Dialog shadow horizontal offset.",
        shadow_modal.offset.x
    ),
    token!(
        "shadows.modal.y",
        KPx,
        "Dialog shadow vertical offset.",
        shadow_modal.offset.y
    ),
    token!(
        "shadows.modal.blur",
        KPx,
        "Dialog shadow blur radius.",
        shadow_modal.blur_radius
    ),
    token!(
        "shadows.modal.spread",
        KPx,
        "Dialog shadow spread.",
        shadow_modal.spread_radius
    ),
];

/// Every token: the plain ones, then the component ones.
pub fn all_tokens() -> impl Iterator<Item = &'static Token> {
    BASE_TOKENS
        .iter()
        .chain(super::components::COMPONENT_TOKENS.iter())
}

/// Finds a token by its dotted path.
pub fn find_token(path: &str) -> Option<&'static Token> {
    all_tokens().find(|token| token.path == path)
}

/// One-line description of a section header, written above `[section]` by the exporter.
pub fn section_doc(section: &str) -> Option<&'static str> {
    Some(match section {
        "colors" => "Colors: #rrggbb, or #rrggbbaa with an alpha channel.",
        "shape" => "Shape: corner radii and border widths, in pixels.",
        "spacing" => "Spacing: the padding/gap scale. `density` multiplies every step.",
        "typography" => {
            "Typography: font families (embedded or installed only) and text sizes in pixels."
        }
        "layout" => "Layout: fixed shell metrics, in pixels.",
        "shadows.pop" => "Shadows: popovers, menus and toasts.",
        "shadows.modal" => "Shadows: dialogs.",
        _ => return None,
    })
}
