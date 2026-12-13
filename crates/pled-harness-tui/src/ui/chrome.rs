//! The shared pieces of the "plaques and bands" visual language: badges, the
//! band bar, section headers, the rounded border set, the permission-mode
//! tone, and the short forms the status row and the rail agree on (a
//! model's tag, a duration).
//! Every widget that draws one of these goes through here, so the look stays
//! one look and the colour fallbacks (RGB → ANSI-16 → glyphs only) live in
//! one place — `Theme::badge` and the derived `surface`/`border` slots.

use ratatui::style::{Modifier, Style};
use ratatui::symbols::border;
use ratatui::text::Span;

use pled_harness_render::{RenderOptions, Theme};
use pled_harness_types::ModelRoute;
use pled_harness_types::state::Mode;
use pled_harness_types::time::format_duration_ms;

#[cfg(test)]
#[path = "chrome_tests.rs"]
mod chrome_tests;

/// `+-|` frame for `ascii_only` terminals.
const ASCII_BORDER: border::Set<'static> = border::Set {
    top_left: "+",
    top_right: "+",
    bottom_left: "+",
    bottom_right: "+",
    vertical_left: "|",
    vertical_right: "|",
    horizontal_top: "-",
    horizontal_bottom: "-",
};

/// ` TEXT ` on the tone's badge style — one cell of padding each side, so the
/// plaque reads as a block even where the background cannot be drawn.
pub fn badge(text: &str, tone: Style, opts: &RenderOptions) -> Span<'static> {
    Span::styled(format!(" {text} "), opts.theme.badge(tone))
}

/// The colour a permission mode is drawn in: the footer's permission line
/// follows it.
pub fn mode_tone(mode: Mode, theme: &Theme) -> Style {
    match mode {
        Mode::Bypass => theme.red,
        Mode::Plan => theme.yellow,
        Mode::Build | Mode::Auto => theme.cyan,
    }
}

/// Section headers in menus, overlays and the rail: bold, uppercase, quiet.
pub fn section_style(opts: &RenderOptions) -> Style {
    opts.theme.dim.add_modifier(Modifier::BOLD)
}

/// A section header span — the text uppercased so every caller agrees.
pub fn section(text: &str, opts: &RenderOptions) -> Span<'static> {
    Span::styled(text.to_uppercase(), section_style(opts))
}

/// The left bar of a band (the user-message plaque).
pub fn band_bar(opts: &RenderOptions) -> &'static str {
    if opts.glyphs.ascii { "|" } else { "▌" }
}

/// Rounded corners, or `+-|` under `ascii_only`.
pub fn border_set(opts: &RenderOptions) -> border::Set<'static> {
    if opts.glyphs.ascii {
        ASCII_BORDER
    } else {
        border::ROUNDED
    }
}

/// The model label of a session in Devin Fusion: `Fusion: lead · sidekick`, each as its
/// short [`model_tag`].
pub fn fusion_tag(pick: &pled_harness_types::FusionPick) -> String {
    format!(
        "Fusion: {} · {}",
        model_tag(&pick.lead),
        model_tag(&pick.sidekick)
    )
}

/// The label of the session's model: the Fusion pair while Fusion is on, else its tag.
pub fn session_model_tag(meta: &pled_harness_types::SessionMeta) -> String {
    match &meta.fusion {
        Some(pick) => fusion_tag(pick),
        None => model_tag(&meta.model),
    }
}

/// A model's short name (`mockMain`'s `opus-5.5`), the same in the status
/// row and the rail: the id without its path and its `claude-` vendor prefix,
/// a trailing snapshot date dropped, the family before the version and the
/// version's digits joined by dots. `claude-opus-5-5` → `opus-5.5`,
/// `claude-3-7-sonnet` → `sonnet-3.7`, `claude-sonnet-4-5-20250929` →
/// `sonnet-4.5`, `gpt-4o-2024-08-06` → `gpt-4o`, `gemini-2-5-pro` →
/// `gemini-2.5-pro`; a name without such parts (`gpt-5.1-codex`,
/// `qwen3.5:397b`) stays as it is.
pub fn model_tag(route: &ModelRoute) -> String {
    let id = route.model.rsplit('/').next().unwrap_or(&route.model);
    let id = id.strip_prefix("claude-").unwrap_or(id);
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let version = |p: &str| digits(p) && p.len() <= 2;
    let mut parts: Vec<&str> = id.split('-').collect();
    // The snapshot date, dashed (`-2024-08-06`) or packed (`-20250929`).
    let n = parts.len();
    let width = |p: &str, w: usize| digits(p) && p.len() == w;
    if n > 3 && width(parts[n - 3], 4) && width(parts[n - 2], 2) && width(parts[n - 1], 2) {
        parts.truncate(n - 3);
    } else if n > 1 && parts.last().is_some_and(|p| digits(p) && p.len() >= 6) {
        parts.pop();
    }
    // Older names lead with the version (`3-7-sonnet`).
    let lead = parts.iter().take_while(|p| version(p)).count();
    if lead < parts.len() {
        parts.rotate_left(lead);
    }
    let mut out: Vec<String> = Vec::with_capacity(parts.len());
    let mut after_version = false;
    for part in parts {
        let is_version = version(part);
        match out.last_mut() {
            Some(last) if is_version && after_version => {
                last.push('.');
                last.push_str(part);
            }
            Some(_) | None => out.push(part.to_string()),
        }
        after_version = is_version;
    }
    out.join("-")
}

/// A duration at a glance: under a second in tenths, rounded up (`0.2s`,
/// as `mockMain`'s cards show it), longer ones as `format_duration_ms`
/// spells them (`7.3s`, `42s`, `1m05s`).
pub fn short_duration(ms: u64) -> String {
    if ms >= 1000 {
        return format_duration_ms(ms);
    }
    let tenths = ms.div_ceil(100);
    format!("{}.{}s", tenths / 10, tenths % 10)
}
