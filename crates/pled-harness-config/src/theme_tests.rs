use std::collections::BTreeMap;
use tempfile::TempDir;

use super::*;
use crate::Paths;

#[test]
fn test_load_builtin_theme() {
    let tmp = TempDir::new().unwrap();
    let paths = Paths::under(tmp.path());
    let cfg = ThemeConfig {
        name: "nord".to_string(),
        overrides: BTreeMap::new(),
    };

    let (palette, warnings) = load_theme(&paths, &cfg);
    assert_eq!(palette.name, "nord");
    assert!(warnings.is_empty());
}

#[test]
fn test_unknown_theme_warning_and_fallback() {
    let tmp = TempDir::new().unwrap();
    let paths = Paths::under(tmp.path());
    let cfg = ThemeConfig {
        name: "nonexistent-theme".to_string(),
        overrides: BTreeMap::new(),
    };

    let (palette, warnings) = load_theme(&paths, &cfg);
    assert_eq!(palette.name, "graphite");
    assert_eq!(warnings.len(), 1);
    let warning = warnings[0].to_string();
    assert!(warning.contains("unknown theme 'nonexistent-theme'"));
    assert!(warning.contains("falling back to 'graphite'"));
}

/// Configs written before graphite replaced the olive palette keep loading,
/// silently, as graphite.
#[test]
fn the_pled_dark_name_loads_graphite() {
    let tmp = TempDir::new().unwrap();
    let paths = Paths::under(tmp.path());
    let cfg = ThemeConfig {
        name: "pled-dark".to_string(),
        overrides: BTreeMap::new(),
    };
    let (palette, warnings) = load_theme(&paths, &cfg);
    assert_eq!(palette.name, "graphite");
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn test_theme_override_application() {
    let tmp = TempDir::new().unwrap();
    let paths = Paths::under(tmp.path());
    let mut overrides = BTreeMap::new();
    overrides.insert("accent".to_string(), "#ff5500".to_string());
    overrides.insert("invalid".to_string(), "not-a-valid-color".to_string());

    let cfg = ThemeConfig {
        name: "graphite".to_string(),
        overrides,
    };

    let (palette, warnings) = load_theme(&paths, &cfg);
    assert_eq!(palette.colors.get("accent").unwrap(), "#ff5500");
    assert_eq!(warnings.len(), 1);
    assert!(
        warnings[0]
            .to_string()
            .contains("unparsable colour 'not-a-valid-color'")
    );
}

#[test]
fn test_write_and_load_user_theme() {
    let tmp = TempDir::new().unwrap();
    let paths = Paths::under(tmp.path());

    let mut colors = BTreeMap::new();
    colors.insert("accent".to_string(), "#123456".to_string());
    let custom = Palette {
        name: "my-custom".to_string(),
        light: false,
        description: "my own dark".to_string(),
        colors,
    };

    let written_path = write_theme(&paths, &custom).unwrap();
    assert!(written_path.exists());

    let names = user_theme_names(&paths);
    assert_eq!(names, vec!["my-custom".to_string()]);

    let cfg = ThemeConfig {
        name: "my-custom".to_string(),
        overrides: BTreeMap::new(),
    };
    let (loaded, warnings) = load_theme(&paths, &cfg);
    assert_eq!(loaded.name, "my-custom");
    assert_eq!(loaded.colors.get("accent").unwrap(), "#123456");
    assert_eq!(loaded.description, "my own dark");
    assert!(warnings.is_empty());
}

#[test]
fn test_next_custom_theme_name() {
    let tmp = TempDir::new().unwrap();
    let paths = Paths::under(tmp.path());

    assert_eq!(next_custom_theme_name(&paths), "custom");

    let pal1 = Palette {
        name: "custom".to_string(),
        light: false,
        description: String::new(),
        colors: BTreeMap::new(),
    };
    write_theme(&paths, &pal1).unwrap();
    assert_eq!(next_custom_theme_name(&paths), "custom-2");

    let pal2 = Palette {
        name: "custom-2".to_string(),
        light: false,
        description: String::new(),
        colors: BTreeMap::new(),
    };
    write_theme(&paths, &pal2).unwrap();
    assert_eq!(next_custom_theme_name(&paths), "custom-3");
}

#[test]
fn a_gui_only_theme_in_theme_name_moves_to_gui_theme() {
    let tmp = TempDir::new().unwrap();
    let paths = Paths::under(tmp.path());
    std::fs::create_dir_all(theme_dir(&paths)).unwrap();
    // A GUI theme file is not a terminal palette; `pled-light` is a terminal one too.
    std::fs::write(
        theme_dir(&paths).join("mine.toml"),
        "id = \"mine\"\n[tokens]\n",
    )
    .unwrap();
    let mut config = pled_harness_types::Config::default();
    for gui_only in ["mine", "unknown-gui-name"] {
        config.theme.name = gui_only.to_string();
        assert_eq!(
            gui_theme_to_migrate(&paths, &config).as_deref(),
            Some(gui_only)
        );
    }
    // A terminal theme stays where it is, and a set `gui.theme` is never overwritten.
    config.theme.name = "nord".to_string();
    assert_eq!(gui_theme_to_migrate(&paths, &config), None);
    config.theme.name = "mine".to_string();
    config.gui.theme = Some("graphite".to_string());
    assert_eq!(gui_theme_to_migrate(&paths, &config), None);
}
