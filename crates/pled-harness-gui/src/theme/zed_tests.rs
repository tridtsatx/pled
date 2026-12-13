use super::*;
use crate::theme::{Theme, ThemeSource, resolve};

const FIXTURE: &str = r##"{
  "$schema": "https://zed.dev/schema/themes/v0.2.0.json",
  "name": "Fixture",
  "author": "tests",
  "themes": [
    {
      "name": "Fixture Dark (Soft)",
      "appearance": "dark",
      "style": {
        "background": "#3b414dff",
        "editor.background": "#282c33ff",
        "panel.background": "#2f343eff",
        "surface.background": "#2f343eff",
        "elevated_surface.background": "#2f343eff",
        "element.background": "#2e343eff",
        "element.hover": "#363c46ff",
        "element.selected": "#454a56ff",
        "border": "#464b57ff",
        "border.variant": "#363c46ff",
        "border.focused": "#47679eff",
        "text": "#dce0e5ff",
        "text.muted": "#a9afbcff",
        "text.placeholder": "#878a98ff",
        "text.accent": "#74ade8ff",
        "created": "#a1c181ff",
        "created.background": "#a1c18119",
        "deleted": "#d07277ff",
        "deleted.background": "#d0727719",
        "warning": "#dfc184ff",
        "info": "#74ade8ff",
        "not-a-color": "oops",
        "syntax": { "keyword": { "color": "#b477cfff", "font_weight": null } }
      }
    },
    {
      "name": "Fixture Light",
      "appearance": "light",
      "style": { "editor.background": "#fafafaff", "text": "#383a41ff", "text.accent": "#3355aaff" }
    }
  ]
}"##;

struct Files(Vec<(String, String)>);

impl ThemeSource for Files {
    fn read(&self, id: &str) -> Result<Option<String>, ThemeError> {
        Ok(self
            .0
            .iter()
            .find(|(name, _)| name == id)
            .map(|(_, text)| text.clone()))
    }
}

fn hex(text: &str) -> gpui::Hsla {
    parse_hex_color(text).expect("valid hex")
}

fn resolved(import: &ImportedTheme) -> Theme {
    let files = Files(vec![(import.id.clone(), import.toml.clone())]);
    resolve(&import.id, &files, &|_| true)
        .expect("an imported theme loads")
        .theme
}

#[test]
fn one_toml_per_variant_with_a_slug_id() {
    let imported = import_zed(FIXTURE).expect("imports");
    let ids: Vec<_> = imported.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["fixture-dark-soft", "fixture-light"]);
    assert_eq!(imported[0].appearance, ThemeMode::Dark);
    assert_eq!(imported[1].appearance, ThemeMode::Light);
    assert!(imported[0].toml.contains("extends = \"graphite\""));
    assert!(imported[1].toml.contains("extends = \"pled-light\""));
}

#[test]
fn style_colors_map_onto_our_tokens() {
    let imported = import_zed(FIXTURE).expect("imports");
    let theme = resolved(&imported[0]);
    assert_eq!(theme.name.as_ref(), "Fixture Dark (Soft)");
    assert_eq!(theme.bg, hex("#282c33"));
    assert_eq!(theme.bg_side, hex("#2f343e"));
    assert_eq!(theme.surface_2, hex("#2e343e"));
    assert_eq!(theme.hover, hex("#363c46"));
    assert_eq!(theme.sel, hex("#454a56"));
    assert_eq!(theme.line, hex("#363c46"));
    assert_eq!(theme.line_strong, hex("#464b57"));
    assert_eq!(theme.fg, hex("#dce0e5"));
    assert_eq!(theme.fg_dim, hex("#a9afbc"));
    assert_eq!(theme.fg_faint, hex("#878a98"));
    assert_eq!(theme.accent, hex("#74ade8"));
    assert_eq!(theme.accent_text, hex("#74ade8"));
    assert_eq!(theme.focus, hex("#47679e"));
    assert_eq!(theme.green, hex("#a1c181"));
    assert_eq!(theme.red, hex("#d07277"));
    assert_eq!(theme.yellow, hex("#dfc184"));
    assert_eq!(theme.cyan, hex("#74ade8"));
    assert_eq!(theme.violet, hex("#b477cf"));
    assert_eq!(theme.diff_add, hex("#a1c18119"));
    assert_eq!(theme.diff_del, hex("#d0727719"));
}

#[test]
fn missing_colors_keep_the_builtin_and_derived_ones_follow_the_mapping() {
    let imported = import_zed(FIXTURE).expect("imports");
    let theme = resolved(&imported[0]);
    // Zed's fixture has no `text.disabled`/`terminal` keys: shapes and untouched colors stay builtin.
    assert_eq!(theme.scrim, Theme::dark().scrim);
    assert_eq!(theme.radii, Theme::dark().radii);
    // Derived: a light accent gets dark text on it, and the soft tint is the accent at 14% (0x24 of 255).
    assert_eq!(theme.on_accent, hex("#141414"));
    assert_eq!(theme.accent_soft, hex("#74ade824"));
    assert!(
        theme.fg_strong != theme.fg,
        "fg_strong is pushed away from fg"
    );

    let light = resolved(&imported[1]);
    assert_eq!(light.mode, ThemeMode::Light);
    assert_eq!(light.bg, hex("#fafafa"));
    // A dark accent gets light text.
    assert_eq!(light.on_accent, hex("#fafafa"));
}

#[test]
fn invalid_input_is_a_clear_error() {
    assert!(matches!(import_zed("{"), Err(ThemeError::Import(m)) if m.contains("JSON")));
    assert!(matches!(import_zed("{}"), Err(ThemeError::Import(m)) if m.contains("themes")));
    assert!(matches!(
        import_zed(r#"{"themes": []}"#),
        Err(ThemeError::Import(m)) if m.contains("no themes")
    ));
    assert!(matches!(
        import_zed(r#"{"themes": [{"name": "x"}]}"#),
        Err(ThemeError::Import(m)) if m.contains("style")
    ));
}

#[test]
fn slugs_are_safe_file_stems() {
    assert_eq!(slug("One Dark (Soft)"), "one-dark-soft");
    assert_eq!(slug("   "), "zed-theme");
    assert!(crate::theme::valid_theme_id(&slug("../..//Ünï—code")));
}
