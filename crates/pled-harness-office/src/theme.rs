//! Canonical deck theme table and Office font allowlist.
//!
//! Ported from plexify `packages/docs-engine/src/themes.ts` and `apps/converter/src/theme.rs`.

use crate::ast::ThemeOverrides;

/// One built-in deck theme (`themes.ts::THEMES`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeEntry {
    pub name: &'static str,
    pub bg: &'static str,
    pub surface: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    pub accent: &'static str,
    pub accent2: &'static str,
    pub bg_default: &'static str,
    pub bg_title: &'static str,
    pub bg_section: &'static str,
}

/// Resolved theme colors with optional per-presentation overrides merged in.
#[derive(Debug, Clone)]
pub struct ResolvedTheme {
    pub name: &'static str,
    pub bg: String,
    pub surface: String,
    pub text: String,
    pub muted: String,
    pub accent: String,
    pub accent2: String,
    pub bg_default: &'static str,
    pub bg_title: &'static str,
    pub bg_section: &'static str,
    pub overrides: Option<ThemeOverrides>,
}

impl ResolvedTheme {
    pub fn background_for(&self, layout: &str) -> &'static str {
        match layout {
            "title" => self.bg_title,
            "section" => self.bg_section,
            _ => self.bg_default,
        }
    }
}

pub const DEFAULT_THEME: &str = "clean";

/// Office-safe font family names accepted in `<span font="…">`.
pub const FONT_STACK_NAMES: &[&str] = &[
    "Georgia",
    "Cambria",
    "Calibri",
    "Verdana",
    "Trebuchet MS",
    "Book Antiqua",
    "Arial Black",
    "Arial",
    "Courier New",
    "Times New Roman",
    "PT Astra Serif",
    "PT Sans",
];

/// All 13 themes matching `packages/docs-engine/src/themes.ts`.
pub static THEMES: [ThemeEntry; 13] = [
    ThemeEntry {
        name: "clean",
        bg: "#ffffff",
        surface: "#f4f6f8",
        text: "#16181d",
        muted: "#6b7280",
        accent: "#2563eb",
        accent2: "#7c3aed",
        bg_default: "solid:#ffffff",
        bg_title: "solid:#ffffff",
        bg_section: "solid:#f2f5f9",
    },
    ThemeEntry {
        name: "midnight",
        bg: "#0f1117",
        surface: "#1a1d27",
        text: "#f2f4f8",
        muted: "#9aa3b2",
        accent: "#6366f1",
        accent2: "#22d3ee",
        bg_default: "solid:#0f1117",
        bg_title: "accent-gradient",
        bg_section: "solid:#1a1d27",
    },
    ThemeEntry {
        name: "ocean",
        bg: "#f0f7fa",
        surface: "#ffffff",
        text: "#0c2d3f",
        muted: "#5b7585",
        accent: "#0e7490",
        accent2: "#06b6d4",
        bg_default: "solid:#f0f7fa",
        bg_title: "accent-gradient",
        bg_section: "accent",
    },
    ThemeEntry {
        name: "warm",
        bg: "#fdf8f2",
        surface: "#fffdf9",
        text: "#3b2b20",
        muted: "#8a7060",
        accent: "#ea580c",
        accent2: "#f59e0b",
        bg_default: "solid:#fdf8f2",
        bg_title: "accent-gradient",
        bg_section: "accent",
    },
    ThemeEntry {
        name: "forest",
        bg: "#f4f7f4",
        surface: "#ffffff",
        text: "#1c2b21",
        muted: "#5f7264",
        accent: "#166534",
        accent2: "#65a30d",
        bg_default: "solid:#f4f7f4",
        bg_title: "accent-gradient",
        bg_section: "accent",
    },
    ThemeEntry {
        name: "contrast",
        bg: "#0a0a0a",
        surface: "#171717",
        text: "#fafafa",
        muted: "#a3a3a3",
        accent: "#facc15",
        accent2: "#fb7185",
        bg_default: "solid:#0a0a0a",
        bg_title: "accent",
        bg_section: "accent-gradient",
    },
    ThemeEntry {
        name: "coral",
        bg: "#fffaf5",
        surface: "#fdf3d8",
        text: "#2a2d43",
        muted: "#8c7f76",
        accent: "#f96167",
        accent2: "#2f3c7e",
        bg_default: "solid:#fffaf5",
        bg_title: "accent-gradient",
        bg_section: "accent",
    },
    ThemeEntry {
        name: "terracotta",
        bg: "#e7e8d1",
        surface: "#f4f5e8",
        text: "#3b2f28",
        muted: "#78705f",
        accent: "#b85042",
        accent2: "#a7beae",
        bg_default: "solid:#e7e8d1",
        bg_title: "accent-gradient",
        bg_section: "accent",
    },
    ThemeEntry {
        name: "teal",
        bg: "#f0fafa",
        surface: "#ffffff",
        text: "#05323a",
        muted: "#52737a",
        accent: "#028090",
        accent2: "#02c39a",
        bg_default: "solid:#f0fafa",
        bg_title: "accent-gradient",
        bg_section: "accent",
    },
    ThemeEntry {
        name: "berry",
        bg: "#f4ecdf",
        surface: "#ece2d0",
        text: "#3d1f2d",
        muted: "#8c6f74",
        accent: "#6d2e46",
        accent2: "#a26769",
        bg_default: "solid:#f4ecdf",
        bg_title: "accent-gradient",
        bg_section: "accent",
    },
    ThemeEntry {
        name: "sage",
        bg: "#f3f7f5",
        surface: "#ffffff",
        text: "#253339",
        muted: "#62757b",
        accent: "#50808e",
        accent2: "#84b59f",
        bg_default: "solid:#f3f7f5",
        bg_title: "accent-gradient",
        bg_section: "accent",
    },
    ThemeEntry {
        name: "cherry",
        bg: "#fcf6f5",
        surface: "#ffffff",
        text: "#3a2326",
        muted: "#8a7378",
        accent: "#990011",
        accent2: "#2f3c7e",
        bg_default: "solid:#fcf6f5",
        bg_title: "accent-gradient",
        bg_section: "accent",
    },
    ThemeEntry {
        name: "custom",
        bg: "#14161a",
        surface: "#1f2229",
        text: "#eef0f4",
        muted: "#9aa1ab",
        accent: "#94a3b8",
        accent2: "#cbd5e1",
        bg_default: "solid:#14161a",
        bg_title: "accent-gradient",
        bg_section: "solid:#1f2229",
    },
];

pub fn has_theme(name: &str) -> bool {
    THEMES.iter().any(|t| t.name == name)
}

pub fn theme_names() -> Vec<&'static str> {
    THEMES.iter().map(|t| t.name).collect()
}

pub fn entry_by_name(name: Option<&str>) -> &'static ThemeEntry {
    if let Some(target) = name
        && let Some(found) = THEMES.iter().find(|t| t.name == target)
    {
        return found;
    }
    // THEMES[0] is always "clean" (DEFAULT_THEME).
    &THEMES[0]
}

/// Resolve a theme by name and merge optional per-presentation color overrides.
pub fn resolve_theme(name: Option<&str>, overrides: Option<&ThemeOverrides>) -> ResolvedTheme {
    let base = entry_by_name(name);
    let ov = overrides.filter(|o| !o.is_empty());
    ResolvedTheme {
        name: base.name,
        bg: ov
            .and_then(|o| o.bg.clone())
            .unwrap_or_else(|| base.bg.to_string()),
        surface: ov
            .and_then(|o| o.surface.clone())
            .unwrap_or_else(|| base.surface.to_string()),
        text: ov
            .and_then(|o| o.text.clone())
            .unwrap_or_else(|| base.text.to_string()),
        muted: ov
            .and_then(|o| o.muted.clone())
            .unwrap_or_else(|| base.muted.to_string()),
        accent: ov
            .and_then(|o| o.accent.clone())
            .unwrap_or_else(|| base.accent.to_string()),
        accent2: ov
            .and_then(|o| o.accent2.clone())
            .unwrap_or_else(|| base.accent2.to_string()),
        bg_default: base.bg_default,
        bg_title: base.bg_title,
        bg_section: base.bg_section,
        overrides: ov.cloned(),
    }
}
