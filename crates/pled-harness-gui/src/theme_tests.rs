use super::*;
use gpui::{Rgba, rgb};

#[test]
fn dark_and_light_tokens_match_spec_hex_values() {
    let dark = Theme::dark();
    assert_eq!(dark.mode, ThemeMode::Dark);
    assert_eq!(dark.bg, rgb(0x161616).into());
    assert_eq!(dark.bg_side, rgb(0x121212).into());
    assert_eq!(dark.surface, rgb(0x1a1a1a).into());
    assert_eq!(dark.surface_2, rgb(0x1f1f1f).into());
    assert_eq!(dark.raised, rgb(0x1d1d1d).into());
    assert_eq!(dark.hover, rgb(0x212121).into());
    assert_eq!(dark.sel, rgb(0x292929).into());
    assert_eq!(dark.line, rgb(0x262626).into());
    assert_eq!(dark.line_strong, rgb(0x363636).into());
    assert_eq!(dark.fg, rgb(0xd4d4d4).into());
    assert_eq!(dark.fg_strong, rgb(0xf0f0f0).into());
    assert_eq!(dark.accent, rgb(0xd9d9d9).into());
    assert_eq!(dark.on_accent, rgb(0x141414).into());
    assert_eq!(dark.diff_add, rgb(0x14261a).into());
    assert_eq!(dark.diff_del, rgb(0x2b1619).into());

    let light = Theme::light();
    assert_eq!(light.mode, ThemeMode::Light);
    assert_eq!(light.bg, rgb(0xfafafa).into());
    assert_eq!(light.bg_side, rgb(0xf3f3f3).into());
    assert_eq!(light.accent_text, rgb(0x1f1f1f).into());
    assert_eq!(light.green, rgb(0x3d7f2a).into());
    assert_eq!(light.red, rgb(0xc0392f).into());
    assert_eq!(light.diff_add_word, rgb(0xc3e6bc).into());
    assert_eq!(light.diff_del_word, rgb(0xf5c4c0).into());
}

#[test]
fn spacing_radii_and_font_scales_match_grid() {
    let theme = Theme::dark();
    assert_eq!(theme.spacing.s4, px(4.0));
    assert_eq!(theme.spacing.s8, px(8.0));
    assert_eq!(theme.spacing.s12, px(12.0));
    assert_eq!(theme.spacing.s16, px(16.0));
    assert_eq!(theme.spacing.s24, px(24.0));
    assert_eq!(theme.spacing.s48, px(48.0));
    assert_eq!(spacing_multiple(&theme, 3.0), px(12.0));

    assert_eq!(theme.radii.xs, px(1.0));
    assert_eq!(theme.radii.sm, px(2.0));
    assert_eq!(theme.radii.md, px(3.0));
    assert_eq!(theme.radii.lg, px(4.0));

    assert_eq!(theme.font_sizes.fs_11, px(11.0));
    assert_eq!(theme.font_sizes.fs_12, px(12.0));
    assert_eq!(theme.font_sizes.fs_13, px(13.0));
    assert_eq!(theme.font_sizes.fs_14, px(14.0));
    assert_eq!(theme.font_sizes.fs_16, px(16.0));
    assert_eq!(theme.font_sizes.fs_20, px(20.0));
    assert_eq!(theme.font_sizes.code, px(12.5));
}

#[test]
fn syntax_color_maps_all_token_kinds_consistently() {
    let theme = Theme::dark();
    assert_eq!(theme.syntax_color(TokenKind::Keyword), theme.violet);
    assert_eq!(theme.syntax_color(TokenKind::String), theme.green);
    assert_eq!(theme.syntax_color(TokenKind::Number), theme.yellow);
    assert_eq!(theme.syntax_color(TokenKind::Type), theme.cyan);
    assert_eq!(theme.syntax_color(TokenKind::Function), theme.fg_strong);
    assert_eq!(theme.syntax_color(TokenKind::Comment), theme.fg_dim);
    assert_eq!(theme.syntax_color(TokenKind::Operator), theme.fg_dim);
}

#[test]
fn parse_hex_color_handles_short_full_and_alpha() {
    assert_eq!(parse_hex_color("#fff"), Some(rgb(0xffffff).into()));
    assert_eq!(parse_hex_color(" #e3A857 "), Some(rgb(0xe3a857).into()));
    let half = parse_hex_color("#00000080").map(Rgba::from);
    assert!(half.is_some());
    if let Some(rgba) = half {
        assert!((rgba.a - (128.0 / 255.0)).abs() < 0.002);
    }
    assert_eq!(parse_hex_color("e3a857"), None);
    assert_eq!(parse_hex_color("#12345"), None);
    assert_eq!(parse_hex_color("#zzzzzz"), None);
}

#[test]
fn mix_clamps_factor_and_interpolates_channels() {
    let black: Hsla = rgb(0x000000).into();
    let white: Hsla = rgb(0xffffff).into();

    let zero = Rgba::from(mix(black, white, -0.5));
    assert!(zero.r.abs() < 0.001 && zero.g.abs() < 0.001 && zero.b.abs() < 0.001);

    let full = Rgba::from(mix(black, white, 2.0));
    assert!((full.r - 1.0).abs() < 0.001);

    let mid = Rgba::from(mix(black, white, 0.5));
    assert!((mid.r - 0.5).abs() < 0.001);
    assert!((mid.g - 0.5).abs() < 0.001);
    assert!((mid.b - 0.5).abs() < 0.001);
}

#[test]
fn surfaces_text_and_accent_are_neutral_gray() {
    for theme in [Theme::dark(), Theme::light()] {
        for color in [
            theme.bg,
            theme.bg_side,
            theme.surface,
            theme.surface_2,
            theme.raised,
            theme.hover,
            theme.sel,
            theme.line,
            theme.line_strong,
            theme.fg,
            theme.fg_strong,
            theme.fg_dim,
            theme.fg_faint,
            theme.accent,
            theme.accent_text,
            theme.on_accent,
            theme.accent_soft,
            theme.accent_line,
            theme.focus,
        ] {
            assert!(color.s < 0.001, "{color:?} is tinted");
        }
    }
}

#[test]
fn switching_themes_leaves_exactly_one_resident_theme() {
    struct Files;
    impl ThemeSource for Files {
        fn read(&self, id: &str) -> Result<Option<String>, ThemeError> {
            Ok((id == "mine")
                .then(|| "[meta]\nextends = \"graphite\"\n[shape]\nradius_md = 9\n".to_owned()))
        }
    }

    let baseline = live::count();
    let mut global = ThemeGlobal(Arc::new(Theme::dark()));
    let first = Arc::downgrade(&global.0);
    for round in 0..50 {
        // A hover preview builds a temporary theme and drops it again.
        let preview = resolve("mine", &Files, &|_| true).expect("preview").theme;
        drop(preview);
        let next = match round % 3 {
            0 => Theme::light(),
            1 => {
                resolve("mine", &Files, &|_| true)
                    .expect("file theme")
                    .theme
            }
            _ => Theme::dark(),
        };
        global.replace(next);
    }
    assert!(
        first.upgrade().is_none(),
        "the first theme must be freed after a swap"
    );
    assert_eq!(Arc::strong_count(&global.0), 1);
    assert_eq!(
        live::count() - baseline,
        1,
        "only the active theme is resident"
    );
}

#[test]
fn baked_theme_stays_small() {
    let size = std::mem::size_of::<Theme>();
    eprintln!("size_of::<Theme>() = {size} bytes");
    // Plain fields only (no maps or strings per token): a few kilobytes at most.
    assert!(size < 4096, "Theme grew to {size} bytes");
}

#[test]
fn builtin_themes_expose_the_documented_tokens_as_plain_fields() {
    let theme = Theme::dark();
    assert_eq!(theme.borders.thin, px(1.0));
    assert_eq!(theme.borders.thick, px(2.0));
    assert_eq!(theme.fonts.ui.as_ref(), "IBM Plex Sans");
    assert_eq!(theme.fonts.mono.as_ref(), "JetBrains Mono");
    assert_eq!(theme.focus_ring_shadow().spread_radius, px(2.0));
}

/// Widgets must take shape and fonts from the theme: a literal border width, a font constant or a
/// fixed corner radius would make a theme file silently not apply there.
#[test]
fn widgets_do_not_hardcode_borders_fonts_or_radii() {
    const FORBIDDEN: [&str; 12] = [
        ".border_1()",
        ".border_2()",
        ".border_b_1()",
        ".border_t_1()",
        ".border_l_1()",
        ".border_r_1()",
        ".border_x_1()",
        ".border_y_1()",
        ".border_l_2()",
        "font_family(MONO)",
        "font_family(UI)",
        ".rounded(px(",
    ];
    fn visit(dir: &std::path::Path, hits: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir)
            .expect("src dir is readable")
            .flatten()
        {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                // Icons draw fixed geometry; theme/ talks about these very strings.
                if name != "icons" && name != "theme" {
                    visit(&path, hits);
                }
            } else if name.ends_with(".rs") && !name.ends_with("_tests.rs") && name != "theme.rs" {
                let text = std::fs::read_to_string(&path).expect("source is readable");
                for pattern in FORBIDDEN {
                    if text.contains(pattern) {
                        hits.push(format!("{}: {pattern}", path.display()));
                    }
                }
            }
        }
    }
    let mut hits = Vec::new();
    visit(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut hits,
    );
    assert!(
        hits.is_empty(),
        "hardcoded shape in widgets:\n{}",
        hits.join("\n")
    );
}
