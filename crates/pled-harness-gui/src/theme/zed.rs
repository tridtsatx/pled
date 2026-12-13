//! Importing Zed theme JSON (`themes/*.json` of a Zed extension) as Pled Harness GUI theme files.
//!
//! Only colors are imported; Zed has no notion of our shapes. Each variant in the file becomes one
//! TOML theme that `extends` the builtin of the same appearance, so every color the mapping cannot
//! fill still has a sensible value.
//!
//! Mapping (Zed `style` key, first present wins, to our token):
//!
//! | token                 | Zed keys                                                    |
//! |-----------------------|-------------------------------------------------------------|
//! | `bg`                  | `editor.background`, `background`                           |
//! | `bg_side`             | `panel.background`, `surface.background`, `background`      |
//! | `surface`             | `surface.background`, `panel.background`                    |
//! | `surface_2`           | `element.background`, `editor.background`                   |
//! | `raised`              | `elevated_surface.background`, `surface.background`         |
//! | `hover`               | `element.hover`, `ghost_element.hover`                      |
//! | `sel`                 | `element.selected`, `ghost_element.selected`, `element.active` |
//! | `line`                | `border.variant`, `border`                                  |
//! | `line_strong`         | `border`, `border.variant`                                  |
//! | `fg`                  | `text`, `editor.foreground`                                 |
//! | `fg_dim`              | `text.muted`                                                |
//! | `fg_faint`            | `text.placeholder`, `text.disabled`                         |
//! | `accent`, `accent_text` | `text.accent`, `border.focused`                           |
//! | `focus`               | `border.focused`, `text.accent`                             |
//! | `green`               | `created`, `success`, `terminal.ansi.green`                 |
//! | `red`                 | `error`, `deleted`, `terminal.ansi.red`                     |
//! | `yellow`              | `warning`, `modified`, `terminal.ansi.yellow`               |
//! | `cyan`                | `info`, `terminal.ansi.cyan`                                |
//! | `violet`              | `syntax.keyword.color`, `terminal.ansi.magenta`             |
//! | `diff_add`, `diff_del` | `created.background`, `deleted.background`                 |
//!
//! Derived (Zed has no equivalent): `fg_strong` is `fg` pushed 45% toward white (dark) or black
//! (light); `on_accent` is near-black or near-white by the accent's luminance; `accent_soft` and
//! `accent_line` are the accent at 14% and 40% alpha; the `*_soft` tints are the hue at 11-12%
//! alpha; `diff_*_word` are green/red at 32% alpha; `hatch` is red at 16% (dark) or 12% (light)
//! alpha. A color Zed omits keeps the builtin value.

use std::fmt::Write as _;

use gpui::{Hsla, Rgba};
use serde_json::{Map, Value};

use super::ThemeMode;
use super::doc::parse_doc;
use super::error::ThemeError;
use super::parse_hex_color;
use super::val::format_color;
use super::{DARK_THEME_ID, LIGHT_THEME_ID, mix};

/// Variants taken from one Zed theme file.
const MAX_VARIANTS: usize = 8;

/// One imported variant, ready to be written to `<id>.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedTheme {
    /// Suggested file stem.
    pub id: String,
    pub name: String,
    pub appearance: ThemeMode,
    pub toml: String,
}

/// Converts the Zed theme file `json` into one theme per variant.
pub fn import_zed(json: &str) -> Result<Vec<ImportedTheme>, ThemeError> {
    let root: Value = serde_json::from_str(json)
        .map_err(|error| ThemeError::Import(format!("not valid JSON: {error}")))?;
    let variants = root
        .get("themes")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ThemeError::Import("not a Zed theme file: no \"themes\" array".to_owned())
        })?;
    let mut imported = Vec::new();
    for variant in variants.iter().take(MAX_VARIANTS) {
        imported.push(import_variant(variant)?);
    }
    if imported.is_empty() {
        return Err(ThemeError::Import("the file contains no themes".to_owned()));
    }
    Ok(imported)
}

fn import_variant(variant: &Value) -> Result<ImportedTheme, ThemeError> {
    let name = variant
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| ThemeError::Import("a theme has no \"name\"".to_owned()))?;
    let appearance = match variant.get("appearance").and_then(Value::as_str) {
        Some("light") => ThemeMode::Light,
        _ => ThemeMode::Dark,
    };
    let style = variant
        .get("style")
        .and_then(Value::as_object)
        .ok_or_else(|| ThemeError::Import(format!("theme {name:?} has no \"style\" object")))?;

    let id = slug(name);
    let toml = render(name, appearance, &map_colors(style, appearance));
    // The output must load: a mapping bug surfaces here, not as a broken file on disk.
    parse_doc(&format!("{id}.toml"), &toml)?;
    Ok(ImportedTheme {
        id,
        name: name.to_owned(),
        appearance,
        toml,
    })
}

/// A file stem for a theme called `name`: `One Dark (Soft)` becomes `one-dark-soft`.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let trimmed = out.trim_end_matches('-');
    if trimmed.is_empty() {
        "zed-theme".to_owned()
    } else {
        trimmed.chars().take(48).collect()
    }
}

struct Lookup<'a> {
    style: &'a Map<String, Value>,
}

impl Lookup<'_> {
    /// The first of `keys` that holds a valid color, with the key that supplied it.
    fn first(&self, keys: &[&'static str]) -> Option<(Hsla, &'static str)> {
        keys.iter().find_map(|key| {
            let text = self.style.get(*key)?.as_str()?;
            parse_hex_color(text).map(|color| (color, *key))
        })
    }

    fn syntax_keyword(&self) -> Option<(Hsla, &'static str)> {
        let text = self
            .style
            .get("syntax")?
            .get("keyword")?
            .get("color")?
            .as_str()?;
        parse_hex_color(text).map(|color| (color, "syntax.keyword.color"))
    }
}

/// Maps the style to `(token, color, source)` rows in our token order.
fn map_colors(
    style: &Map<String, Value>,
    appearance: ThemeMode,
) -> Vec<(&'static str, Hsla, String)> {
    let lookup = Lookup { style };
    let mut rows: Vec<(&'static str, Hsla, String)> = Vec::new();
    let mut put = |token: &'static str, found: Option<(Hsla, &'static str)>| {
        if let Some((color, source)) = found {
            rows.push((token, color, source.to_owned()));
        }
    };
    let mut derived = Vec::new();

    put("bg", lookup.first(&["editor.background", "background"]));
    put(
        "bg_side",
        lookup.first(&["panel.background", "surface.background", "background"]),
    );
    put(
        "surface",
        lookup.first(&["surface.background", "panel.background"]),
    );
    put(
        "surface_2",
        lookup.first(&["element.background", "editor.background"]),
    );
    put(
        "raised",
        lookup.first(&["elevated_surface.background", "surface.background"]),
    );
    put(
        "hover",
        lookup.first(&["element.hover", "ghost_element.hover"]),
    );
    put(
        "sel",
        lookup.first(&[
            "element.selected",
            "ghost_element.selected",
            "element.active",
        ]),
    );
    put("line", lookup.first(&["border.variant", "border"]));
    put("line_strong", lookup.first(&["border", "border.variant"]));

    let fg = lookup.first(&["text", "editor.foreground"]);
    put("fg", fg);
    if let Some((fg, _)) = fg {
        let extreme = match appearance {
            ThemeMode::Dark => gpui::white(),
            ThemeMode::Light => gpui::black(),
        };
        derived.push((
            "fg_strong",
            mix(fg, extreme, 0.45),
            "derived from fg".to_owned(),
        ));
    }
    put("fg_dim", lookup.first(&["text.muted"]));
    put(
        "fg_faint",
        lookup.first(&["text.placeholder", "text.disabled"]),
    );

    let accent = lookup.first(&["text.accent", "border.focused"]);
    put("accent", accent);
    put("accent_text", accent);
    put("focus", lookup.first(&["border.focused", "text.accent"]));
    if let Some((accent, _)) = accent {
        let on_accent = if luminance(accent) > 0.45 {
            "#141414"
        } else {
            "#fafafa"
        };
        if let Some(color) = parse_hex_color(on_accent) {
            derived.push((
                "on_accent",
                color,
                "derived from the accent's luminance".to_owned(),
            ));
        }
        derived.push((
            "accent_soft",
            accent.opacity(0.14),
            "accent at 14% alpha".to_owned(),
        ));
        derived.push((
            "accent_line",
            accent.opacity(0.40),
            "accent at 40% alpha".to_owned(),
        ));
    }

    let green = lookup.first(&["created", "success", "terminal.ansi.green"]);
    let red = lookup.first(&["error", "deleted", "terminal.ansi.red"]);
    let yellow = lookup.first(&["warning", "modified", "terminal.ansi.yellow"]);
    let cyan = lookup.first(&["info", "terminal.ansi.cyan"]);
    let violet = lookup
        .syntax_keyword()
        .or_else(|| lookup.first(&["terminal.ansi.magenta"]));
    put("green", green);
    put("red", red);
    put("yellow", yellow);
    put("cyan", cyan);
    put("violet", violet);
    for (token, hue, alpha) in [
        ("green_soft", green, 0.12),
        ("red_soft", red, 0.12),
        ("yellow_soft", yellow, 0.11),
        ("cyan_soft", cyan, 0.12),
    ] {
        if let Some((color, _)) = hue {
            derived.push((
                token,
                color.opacity(alpha),
                format!("hue at {}% alpha", (alpha * 100.0).round()),
            ));
        }
    }

    put("diff_add", lookup.first(&["created.background"]));
    put("diff_del", lookup.first(&["deleted.background"]));
    if let Some((color, _)) = green {
        derived.push((
            "diff_add_word",
            color.opacity(0.32),
            "green at 32% alpha".to_owned(),
        ));
    }
    if let Some((color, _)) = red {
        derived.push((
            "diff_del_word",
            color.opacity(0.32),
            "red at 32% alpha".to_owned(),
        ));
        let alpha = match appearance {
            ThemeMode::Dark => 0.16,
            ThemeMode::Light => 0.12,
        };
        derived.push(("hatch", color.opacity(alpha), "red, translucent".to_owned()));
    }

    rows.extend(derived);
    rows.sort_by_key(|(token, _, _)| color_order(token));
    rows
}

/// Position of a color token in the registry, so the output keeps the exporter's order.
fn color_order(token: &str) -> usize {
    let path = format!("colors.{token}");
    super::tokens::BASE_TOKENS
        .iter()
        .position(|candidate| candidate.path == path)
        .unwrap_or(usize::MAX)
}

fn luminance(color: Hsla) -> f32 {
    let rgba: Rgba = color.into();
    0.2126 * rgba.r + 0.7152 * rgba.g + 0.0722 * rgba.b
}

fn render(name: &str, appearance: ThemeMode, rows: &[(&'static str, Hsla, String)]) -> String {
    let (extends, appearance_text) = match appearance {
        ThemeMode::Dark => (DARK_THEME_ID, "dark"),
        ThemeMode::Light => (LIGHT_THEME_ID, "light"),
    };
    let mut out = format!(
        "# Imported from a Zed theme. Colors only; shapes come from `extends`.\n\
         # Each color notes the Zed key it came from.\n\n\
         [meta]\n\
         name = {name:?}\n\
         appearance = \"{appearance_text}\"\n\
         extends = \"{extends}\"\n\n\
         [colors]\n"
    );
    for (token, color, source) in rows {
        let _ = writeln!(out, "{token} = {}  # {source}", format_color(*color));
    }
    out
}

#[cfg(test)]
#[path = "zed_tests.rs"]
mod zed_tests;
