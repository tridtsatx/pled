use std::collections::HashMap;

use gpui::px;

use super::*;
use crate::theme::{Theme, ThemeMode, parse_hex_color};

struct MapSource(HashMap<&'static str, &'static str>);

impl ThemeSource for MapSource {
    fn read(&self, id: &str) -> Result<Option<String>, ThemeError> {
        Ok(self.0.get(id).map(|text| (*text).to_owned()))
    }
}

fn source(files: &[(&'static str, &'static str)]) -> MapSource {
    MapSource(files.iter().copied().collect())
}

fn any_font(_: &str) -> bool {
    true
}

fn color(hex: &str) -> gpui::Hsla {
    parse_hex_color(hex).expect("valid hex")
}

#[test]
fn builtin_names_resolve_without_files() {
    let none = source(&[]);
    for (id, mode) in [
        ("graphite", ThemeMode::Dark),
        ("pled-dark", ThemeMode::Dark),
        ("pled-light", ThemeMode::Light),
    ] {
        let resolved = resolve(id, &none, &any_font).expect("builtin");
        assert_eq!(resolved.theme.mode, mode, "{id}");
        assert!(resolved.warnings.is_empty());
    }
    assert!(matches!(
        resolve("missing", &none, &any_font),
        Err(ThemeError::NotFound(name)) if name == "missing"
    ));
}

#[test]
fn extends_and_component_overrides_bake_into_concrete_values() {
    let files = source(&[
        (
            "base",
            r##"
[meta]
name = "Base"
extends = "graphite"
[colors]
bg = "#101820"
accent = "#ff8800"
[shape]
radius_md = 6
[spacing]
density = 1.5
[components.button]
height = 36
radius = 12
[components.card]
bg = "#223344"
"##,
        ),
        (
            "child",
            r##"
[meta]
name = "Child"
extends = "base"
[colors]
accent = "#00ccaa"
[components.button]
height = 40
border_width = 2
"##,
        ),
    ]);
    let theme = resolve("child", &files, &any_font).expect("resolves").theme;

    assert_eq!(theme.name.as_ref(), "Child");
    assert_eq!(theme.mode, ThemeMode::Dark);
    // The child's own value wins; the parent's survives where the child is silent.
    assert_eq!(theme.accent, color("#00ccaa"));
    assert_eq!(theme.bg, color("#101820"));
    // Untouched tokens come from the builtin at the end of the chain.
    assert_eq!(theme.fg, Theme::dark().fg);
    // A base token reshapes every component that follows it...
    assert_eq!(theme.radii.md, px(6.0));
    assert_eq!(theme.components.toast.radius, px(6.0));
    assert_eq!(theme.components.card.radius, px(6.0));
    // ...density scales the spacing steps, and components derived from them follow...
    assert_eq!(theme.spacing.s8, px(12.0));
    assert_eq!(theme.components.popover.padding, px(6.0));
    // ...and a pinned component value stays put, child over parent field by field.
    assert_eq!(theme.components.button.radius, px(12.0));
    assert_eq!(theme.components.button.height, px(40.0));
    assert_eq!(theme.components.button.border_width, px(2.0));
    assert_eq!(theme.components.card.bg, color("#223344"));
    // Unpinned component colors derive from the final base colors.
    assert_eq!(theme.components.tool_card.bg, theme.surface);
}

#[test]
fn a_childs_density_replaces_its_parents_instead_of_compounding() {
    let files = source(&[
        ("a", "[spacing]\ndensity = 2\n"),
        ("b", "[meta]\nextends = \"a\"\n[spacing]\ndensity = 0.5\n"),
        ("c", "[meta]\nextends = \"a\"\n"),
    ]);
    let b = resolve("b", &files, &any_font).expect("b").theme;
    assert_eq!(b.spacing.s8, px(4.0));
    let c = resolve("c", &files, &any_font).expect("c").theme;
    assert_eq!(c.spacing.s8, px(16.0));
}

#[test]
fn appearance_picks_the_base_and_the_mode() {
    let files = source(&[
        ("light-one", "[meta]\nappearance = \"light\"\n"),
        (
            "dark-on-light",
            "[meta]\nextends = \"pled-light\"\nappearance = \"dark\"\n",
        ),
    ]);
    let light = resolve("light-one", &files, &any_font)
        .expect("light")
        .theme;
    assert_eq!(light.mode, ThemeMode::Light);
    assert_eq!(light.bg, Theme::light().bg);
    assert_eq!(light.name.as_ref(), "light-one");
    let odd = resolve("dark-on-light", &files, &any_font)
        .expect("odd")
        .theme;
    assert_eq!(odd.mode, ThemeMode::Dark);
    assert_eq!(odd.bg, Theme::light().bg);
}

#[test]
fn extends_cycles_are_reported_not_followed() {
    let files = source(&[
        ("a", "[meta]\nextends = \"b\"\n"),
        ("b", "[meta]\nextends = \"c\"\n"),
        ("c", "[meta]\nextends = \"a\"\n"),
        ("me", "[meta]\nextends = \"me\"\n"),
    ]);
    match resolve("a", &files, &any_font) {
        Err(ThemeError::Cycle(path)) => assert_eq!(path, ["a", "b", "c", "a"]),
        other => panic!("expected a cycle, got {other:?}"),
    }
    assert!(matches!(
        resolve("me", &files, &any_font),
        Err(ThemeError::Cycle(path)) if path == ["me", "me"]
    ));
}

#[test]
fn a_missing_parent_and_a_bad_name_are_errors() {
    let files = source(&[("child", "[meta]\nextends = \"ghost\"\n")]);
    assert!(matches!(
        resolve("child", &files, &any_font),
        Err(ThemeError::NotFound(name)) if name == "ghost"
    ));
    assert!(matches!(
        resolve("../x", &files, &any_font),
        Err(ThemeError::BadName(_))
    ));
}

#[test]
fn errors_name_the_file_and_position() {
    let files = source(&[("broken", "[colors]\nbg = \"nope\"\n")]);
    let message = resolve("broken", &files, &any_font)
        .expect_err("invalid color")
        .to_string();
    assert!(message.starts_with("broken.toml:2:"), "{message}");
    assert!(message.contains("colors.bg"), "{message}");
}

#[test]
fn unknown_fonts_fall_back_with_a_warning() {
    let files = source(&[(
        "fonty",
        "[typography]\nui = \"Comic Nonexistent\"\nmono = \"JetBrains Mono\"\n",
    )]);
    let only_embedded = |name: &str| name == "JetBrains Mono" || name == "IBM Plex Sans";
    let resolved = resolve("fonty", &files, &only_embedded).expect("loads");
    assert_eq!(resolved.theme.fonts.ui.as_ref(), "IBM Plex Sans");
    assert_eq!(resolved.warnings.len(), 1);
    assert!(resolved.warnings[0].message.contains("Comic Nonexistent"));

    let installed = |name: &str| name == "Comic Nonexistent" || name == "JetBrains Mono";
    let resolved = resolve("fonty", &files, &installed).expect("loads");
    assert_eq!(resolved.theme.fonts.ui.as_ref(), "Comic Nonexistent");
    assert!(resolved.warnings.is_empty());
}

#[test]
fn warnings_from_every_file_in_the_chain_are_collected() {
    let files = source(&[
        ("p", "[colors]\nacent = \"#ffffff\"\n"),
        ("c", "[meta]\nextends = \"p\"\n[bogus]\nx = 1\n"),
    ]);
    let resolved = resolve("c", &files, &any_font).expect("loads");
    assert_eq!(resolved.warnings.len(), 2);
}

#[test]
fn extends_chains_are_depth_limited() {
    let files = source(&[
        ("t0", "[meta]\nextends = \"t1\"\n"),
        ("t1", "[meta]\nextends = \"t2\"\n"),
        ("t2", "[meta]\nextends = \"t3\"\n"),
        ("t3", "[meta]\nextends = \"t4\"\n"),
        ("t4", "[meta]\nextends = \"t5\"\n"),
        ("t5", "[meta]\nextends = \"t6\"\n"),
        ("t6", "[meta]\nextends = \"t7\"\n"),
        ("t7", "[meta]\nextends = \"t8\"\n"),
        ("t8", "[meta]\nextends = \"t9\"\n"),
        ("t9", ""),
    ]);
    assert!(matches!(
        resolve("t0", &files, &any_font),
        Err(ThemeError::Invalid(_))
    ));
}

#[test]
fn the_shipped_rounded_soft_example_loads_cleanly_and_reshapes_the_ui() {
    struct Example;
    impl ThemeSource for Example {
        fn read(&self, id: &str) -> Result<Option<String>, ThemeError> {
            Ok((id == "rounded-soft")
                .then(|| include_str!("../../assets/themes/rounded-soft.toml").to_owned()))
        }
    }
    let resolved = resolve("rounded-soft", &Example, &any_font).expect("the example loads");
    assert!(resolved.warnings.is_empty(), "{:?}", resolved.warnings);
    let theme = resolved.theme;
    let graphite = Theme::dark();
    assert_eq!(theme.name.as_ref(), "Rounded Soft");
    assert_eq!(
        theme.fg, graphite.fg,
        "colors it does not set come from graphite"
    );
    assert!(theme.radii.md > graphite.radii.md && theme.radii.sm > graphite.radii.sm);
    assert!(theme.spacing.s8 > graphite.spacing.s8);
    assert!(theme.components.button.radius > graphite.components.button.radius);
    assert_eq!(theme.components.button.height, px(32.0));
    assert_eq!(theme.components.switch.width, px(36.0));
}
