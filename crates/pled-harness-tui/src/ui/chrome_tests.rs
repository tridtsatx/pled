use pled_harness_render::ColorMode;

use super::*;

fn opts(ascii: bool) -> RenderOptions {
    RenderOptions::with_theme_color(40, ascii, Theme::truecolor(), ColorMode::Truecolor)
}

#[test]
fn a_badge_is_padded_and_takes_the_tone_as_its_plaque() {
    let opts = opts(false);
    let badge = badge("BYPASS", opts.theme.red, &opts);
    assert_eq!(badge.content, " BYPASS ");
    assert_eq!(badge.style, opts.theme.badge(opts.theme.red));
}

#[test]
fn sections_are_uppercase_and_bold() {
    let opts = opts(false);
    let span = section("Recent", &opts);
    assert_eq!(span.content, "RECENT");
    assert!(span.style.add_modifier.contains(Modifier::BOLD));
}

#[test]
fn the_border_set_is_rounded_or_ascii() {
    assert_eq!(border_set(&opts(false)), border::ROUNDED);
    assert_eq!(border_set(&opts(true)).top_left, "+");
}

#[test]
fn the_mode_tone_follows_the_permission_mode() {
    let theme = Theme::truecolor();
    assert_eq!(mode_tone(Mode::Bypass, &theme), theme.red);
    assert_eq!(mode_tone(Mode::Plan, &theme), theme.yellow);
    assert_eq!(mode_tone(Mode::Build, &theme), theme.cyan);
    assert_eq!(mode_tone(Mode::Auto, &theme), theme.cyan);
}

#[test]
fn model_tags_are_short_with_dotted_versions() {
    let tag = |model: &str| model_tag(&pled_harness_types::ModelRoute::new("p", model));
    assert_eq!(tag("claude-opus-5-5"), "opus-5.5");
    assert_eq!(tag("claude-3-7-sonnet"), "sonnet-3.7");
    assert_eq!(tag("claude-sonnet-4-5-20250929"), "sonnet-4.5");
    assert_eq!(tag("claude-3-5-haiku-20241022"), "haiku-3.5");
    assert_eq!(tag("claude-opus"), "opus");
    assert_eq!(tag("gemini-2-5-pro"), "gemini-2.5-pro");
    assert_eq!(tag("z-ai/glm-4-6"), "glm-4.6");
    assert_eq!(tag("gpt-5.1-codex"), "gpt-5.1-codex");
    assert_eq!(tag("qwen3.5:397b"), "qwen3.5:397b");
    assert_eq!(tag("gpt-oss-120b"), "gpt-oss-120b");
    // A dashed snapshot date goes whole, never as a `2024-08.06` version.
    assert_eq!(tag("gpt-4o-2024-08-06"), "gpt-4o");
    assert_eq!(tag("openai/gpt-4-1-2025-04-14"), "gpt-4.1");
    assert_eq!(tag("gpt-4o-20240806"), "gpt-4o");
}

#[test]
fn short_durations_show_tenths_under_a_second() {
    assert_eq!(short_duration(200), "0.2s");
    assert_eq!(short_duration(40), "0.1s");
    assert_eq!(short_duration(950), "1.0s");
    assert_eq!(short_duration(0), "0.0s");
    assert_eq!(short_duration(1200), "1.2s");
    assert_eq!(short_duration(72_000), "1m12s");
}

#[test]
fn a_fusion_session_shows_the_pair_not_the_lead() {
    use pled_harness_types::{FusionPick, ModelRoute, SessionId, SessionMeta};
    let mut meta = SessionMeta::new(
        SessionId::new("s1"),
        std::path::PathBuf::from("/tmp"),
        ModelRoute::new("devin", "claude-opus-5-5"),
    );
    assert_eq!(session_model_tag(&meta), "opus-5.5");
    meta.fusion = Some(FusionPick {
        lead: ModelRoute::new("devin", "claude-opus-5-5"),
        sidekick: ModelRoute::new("devin", "claude-sonnet-4-5-20250929"),
    });
    assert_eq!(session_model_tag(&meta), "Fusion: opus-5.5 · sonnet-4.5");
}
