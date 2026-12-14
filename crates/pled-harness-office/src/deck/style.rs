//! Slide design system: type scale tiers, spacing, and WCAG-checked color roles.
//!
//! Ported from plexify `packages/docs-engine/src/deck/style.ts`.

use crate::theme::ResolvedTheme;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Tier {
    pub base: f32,
    pub min: f32,
    pub max: f32,
    pub lh: f32,
}

const fn tier(base: f32, min: f32, max: f32, lh: f32) -> Tier {
    Tier { base, min, max, lh }
}

pub(crate) const TIER_HERO_TITLE: Tier = tier(60.0, 40.0, 66.0, 1.08);
pub(crate) const TIER_COVER_TITLE: Tier = tier(54.0, 36.0, 60.0, 1.08);
pub(crate) const TIER_SECTION_TITLE: Tier = tier(48.0, 32.0, 54.0, 1.1);
pub(crate) const TIER_TITLE: Tier = tier(36.0, 28.0, 40.0, 1.14);
pub(crate) const TIER_SUBTITLE: Tier = tier(24.0, 18.0, 28.0, 1.3);
pub(crate) const TIER_BODY: Tier = tier(22.0, 18.0, 26.0, 1.35);
pub(crate) const TIER_H1: Tier = tier(30.0, 22.0, 34.0, 1.2);
pub(crate) const TIER_H2: Tier = tier(26.0, 20.0, 30.0, 1.2);
pub(crate) const TIER_H3: Tier = tier(23.0, 18.0, 26.0, 1.25);
pub(crate) const TIER_QUOTE: Tier = tier(34.0, 26.0, 40.0, 1.3);
pub(crate) const TIER_QUOTE_INLINE: Tier = tier(24.0, 18.0, 28.0, 1.35);
pub(crate) const TIER_CAPTION: Tier = tier(16.0, 14.0, 18.0, 1.3);
pub(crate) const TIER_CARD_TITLE: Tier = tier(34.0, 24.0, 40.0, 1.1);
pub(crate) const TIER_CARD_TEXT: Tier = tier(18.0, 14.0, 20.0, 1.32);
pub(crate) const TIER_STAT_VALUE: Tier = tier(44.0, 30.0, 50.0, 1.05);
pub(crate) const TIER_STAT_VALUE_BIG: Tier = tier(64.0, 40.0, 72.0, 1.05);
pub(crate) const TIER_BIG_NUMBER: Tier = tier(104.0, 64.0, 120.0, 1.0);
pub(crate) const TIER_PRICE: Tier = tier(52.0, 36.0, 60.0, 1.05);
pub(crate) const TIER_CTA: Tier = tier(19.0, 16.0, 21.0, 1.25);
pub(crate) const TIER_TABLE: Tier = tier(17.0, 14.0, 19.0, 1.3);

pub(crate) fn size_at(t: Tier, s: f32) -> f32 {
    ((t.base * s).clamp(t.min, t.max) * 10.0).round() / 10.0
}

pub(crate) const SCALE_MIN: f32 = 0.5;
pub(crate) const SCALE_MAX: f32 = 1.25;

pub(crate) const META_EYEBROW: f32 = 13.0;
pub(crate) const META_EYEBROW_TRACKING: f32 = 2.2;
pub(crate) const META_FOOTER: f32 = 10.5;
pub(crate) const META_FOOTER_TRACKING: f32 = 1.6;
pub(crate) const META_CREDIT: f32 = 10.0;
pub(crate) const META_PRICE_LABEL: f32 = 12.0;

pub(crate) const SPACE_MARGIN_X: f32 = 64.0;
pub(crate) const SPACE_MARGIN_TOP: f32 = 56.0;
pub(crate) const SPACE_CONTENT_BOTTOM: f32 = 480.0;
pub(crate) const SPACE_FOOTER_Y: f32 = 504.0;
pub(crate) const SPACE_SPLIT_IMAGE_W: f32 = 432.0;
pub(crate) const SPACE_SPLIT_PAD_X: f32 = 56.0;
pub(crate) const SPACE_EYEBROW_GAP: f32 = 14.0;
pub(crate) const SPACE_TITLE_GAP: f32 = 24.0;
pub(crate) const SPACE_BLOCK_GAP: f32 = 18.0;
pub(crate) const SPACE_COLUMN_GAP: f32 = 48.0;
pub(crate) const SPACE_LIST_ITEM_GAP: f32 = 0.4;
pub(crate) const SPACE_CARD_GAP: f32 = 20.0;
pub(crate) const SPACE_CARD_PAD: f32 = 22.0;
pub(crate) const SPACE_CARD_RADIUS: f32 = 14.0;
pub(crate) const SPACE_RULE_W: f32 = 64.0;
pub(crate) const SPACE_RULE_H: f32 = 5.0;

pub(crate) const SLIDE_FONT: &str = "Arial";
pub(crate) const MONO_FONT: &str = "Courier New";

pub(crate) fn hex_color(color: Option<&str>) -> Option<String> {
    let raw = color?.trim().to_ascii_lowercase();
    let named = match raw.as_str() {
        "black" => Some("#000000"),
        "white" => Some("#ffffff"),
        "red" => Some("#ff0000"),
        "green" => Some("#008000"),
        "blue" => Some("#0000ff"),
        "yellow" => Some("#ffff00"),
        "orange" => Some("#ffa500"),
        "purple" => Some("#800080"),
        "gray" | "grey" => Some("#808080"),
        "silver" => Some("#c0c0c0"),
        "maroon" => Some("#800000"),
        "navy" => Some("#000080"),
        "teal" => Some("#008080"),
        "olive" => Some("#808000"),
        "lime" => Some("#00ff00"),
        "aqua" | "cyan" => Some("#00ffff"),
        "magenta" | "fuchsia" => Some("#ff00ff"),
        _ => None,
    };
    if let Some(n) = named {
        return Some(n.to_string());
    }
    let digits = raw.strip_prefix('#')?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match digits.len() {
        3 => {
            let mut out = String::with_capacity(7);
            out.push('#');
            for ch in digits.chars() {
                out.push(ch);
                out.push(ch);
            }
            Some(out)
        }
        6 => Some(format!("#{digits}")),
        _ => None,
    }
}

fn rgb(color: &str) -> [u8; 3] {
    let h = hex_color(Some(color)).unwrap_or_else(|| "#000000".to_string());
    let parse = |s: &str| u8::from_str_radix(s, 16).unwrap_or(0);
    [parse(&h[1..3]), parse(&h[3..5]), parse(&h[5..7])]
}

pub(crate) fn mix(a: &str, b: &str, t: f64) -> String {
    let x = rgb(a);
    let y = rgb(b);
    let ch = |i: usize| -> u8 {
        (f64::from(x[i]) + (f64::from(y[i]) - f64::from(x[i])) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    format!("#{:02x}{:02x}{:02x}", ch(0), ch(1), ch(2))
}

pub(crate) fn luminance(color: &str) -> f64 {
    let lin = |c: u8| {
        let v = f64::from(c) / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let [r, g, b] = rgb(color);
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

pub(crate) fn contrast(a: &str, b: &str) -> f64 {
    let la = luminance(a);
    let lb = luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

pub(crate) fn readable(preferred: &str, bg: &str, ratio: f64) -> String {
    if contrast(preferred, bg) >= ratio {
        return preferred.to_string();
    }
    let toward = if luminance(bg) < 0.18 {
        "#ffffff"
    } else {
        "#000000"
    };
    for step in 1..=10 {
        let c = mix(preferred, toward, f64::from(step) * 0.1);
        if contrast(&c, bg) >= ratio {
            return c;
        }
    }
    toward.to_string()
}

#[derive(Debug, Clone)]
pub(crate) struct Palette {
    pub ink: String,
    pub muted: String,
    pub accent: String,
    pub accent2: String,
    pub surface: String,
    pub on_accent: String,
    pub header_fill: String,
    pub header_ink: String,
    pub border: String,
}

pub(crate) fn palette(theme: &ResolvedTheme, ground: &str) -> Palette {
    let dark = luminance(ground) < 0.18;
    let ink = readable(&theme.text, ground, 7.0);
    let accent = readable(&theme.accent, ground, 3.0);
    let muted = readable(&theme.muted, ground, 4.5);
    let preferred_surface = &theme.surface;
    let separated = contrast(preferred_surface, ground) > 1.04;
    let has_surface_override = theme
        .overrides
        .as_ref()
        .is_some_and(|o| o.surface.is_some());
    let use_preferred = if has_surface_override {
        separated
            && contrast(preferred_surface, &ink) >= 4.5
            && contrast(preferred_surface, &muted) >= 4.5
            && contrast(preferred_surface, &accent) >= 3.0
    } else {
        !dark && separated
    };
    let surface = if use_preferred {
        preferred_surface.clone()
    } else {
        mix(
            ground,
            if dark { "#ffffff" } else { "#000000" },
            if dark { 0.08 } else { 0.05 },
        )
    };
    let on_accent = if contrast("#ffffff", &accent) >= contrast("#16181d", &accent) {
        "#ffffff".to_string()
    } else {
        "#16181d".to_string()
    };
    let header_ink = if contrast("#ffffff", &theme.accent) >= 3.0 {
        "#ffffff".to_string()
    } else {
        readable("#16181d", &theme.accent, 4.5)
    };
    Palette {
        ink: ink.clone(),
        muted,
        accent,
        accent2: readable(&theme.accent2, ground, 1.8),
        surface,
        on_accent,
        header_fill: readable(&theme.accent, ground, 1.5),
        header_ink,
        border: mix(ground, &ink, 0.25),
    }
}

pub(crate) fn photo_palette(theme: &ResolvedTheme) -> Palette {
    let mut base = palette(theme, "#111111");
    base.ink = "#ffffff".to_string();
    base.muted = "#dfe2e7".to_string();
    base
}
