//! Theme loading and management.
//!
//! Resolves theme names against built-ins and `<config dir>/themes/<name>.toml`,
//! applies overrides, lists user themes, and writes custom palettes to disk.

use std::path::PathBuf;

use pled_harness_i18n::t;
use pled_harness_render::Palette;
use pled_harness_types::ThemeConfig;

use crate::Paths;

#[derive(Debug, thiserror::Error)]
pub enum ThemeWarning {
    #[error("{}", t!("config-theme-parse", path = .path.display().to_string(), error = .source.to_string()))]
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error("{}", t!("config-theme-read", path = .path.display().to_string(), error = .source.to_string()))]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{}", t!("config-theme-unknown", name = .name, fallback = .fallback))]
    Unknown { name: String, fallback: String },
    #[error("{}", t!("config-theme-color", value = .value, key = .key))]
    Color { value: String, key: String },
}

/// Resolve `cfg.name` against built-in palettes first (aliases included, so
/// `pled-dark` loads graphite), then `<config dir>/themes/<name>.toml`.
/// Applies `cfg.overrides` last. Returns human-readable warnings for unknown theme names or
/// unparsable colours instead of failing.
pub fn load_theme(paths: &Paths, cfg: &ThemeConfig) -> (Palette, Vec<ThemeWarning>) {
    let mut warnings = Vec::new();
    let fallback = pled_harness_render::default_palette();

    let mut palette = if let Some(p) = pled_harness_render::find_builtin(&cfg.name) {
        p.clone()
    } else {
        let theme_dir = theme_dir(paths);
        let theme_file = theme_dir.join(format!("{}.toml", cfg.name));

        if theme_file.exists() {
            match std::fs::read_to_string(&theme_file) {
                Ok(text) => match toml::from_str::<Palette>(&text) {
                    Ok(p) => p,
                    Err(e) => {
                        warnings.push(ThemeWarning::Parse {
                            path: theme_file,
                            source: e,
                        });
                        fallback.clone()
                    }
                },
                Err(e) => {
                    warnings.push(ThemeWarning::Read {
                        path: theme_file,
                        source: e,
                    });
                    fallback.clone()
                }
            }
        } else {
            warnings.push(ThemeWarning::Unknown {
                name: cfg.name.clone(),
                fallback: fallback.name.clone(),
            });
            fallback.clone()
        }
    };

    for (key, val) in &cfg.overrides {
        if pled_harness_render::parse_color(val).is_some() {
            palette.colors.insert(key.clone(), val.clone());
        } else {
            warnings.push(ThemeWarning::Color {
                value: val.clone(),
                key: key.clone(),
            });
        }
    }

    (palette, warnings)
}

/// Whether the terminal UI can show theme `name`: one of its built-in palettes, or a
/// file in its palette format. A GUI theme file (another format) or a GUI-only
/// built-in (`pled-light`) is not.
pub fn is_tui_theme(paths: &Paths, name: &str) -> bool {
    if pled_harness_render::find_builtin(name).is_some() {
        return true;
    }
    std::fs::read_to_string(theme_dir(paths).join(format!("{name}.toml")))
        .is_ok_and(|text| toml::from_str::<Palette>(&text).is_ok())
}

/// The GUI theme an older config kept in the shared `theme.name`: when `[gui] theme`
/// is not set and `theme.name` names something the terminal UI cannot show, that
/// name is the GUI's. The caller moves it to `gui.theme` and clears `theme.name`.
pub fn gui_theme_to_migrate(paths: &Paths, config: &pled_harness_types::Config) -> Option<String> {
    if config.gui.theme.is_some() {
        return None;
    }
    let name = config.theme.name.trim();
    (!name.is_empty() && !is_tui_theme(paths, name)).then(|| name.to_string())
}

/// Directory for user themes: `<config dir>/themes`.
pub fn theme_dir(paths: &Paths) -> PathBuf {
    paths
        .config_file
        .parent()
        .map(|p| p.join("themes"))
        .unwrap_or_else(|| PathBuf::from("themes"))
}

/// Names of user-defined themes found in `<config dir>/themes/*.toml` (sorted).
pub fn user_theme_names(paths: &Paths) -> Vec<String> {
    let dir = theme_dir(paths);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };

    let mut names = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "toml")
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            names.push(stem.to_string());
        }
    }
    names.sort();
    names
}

/// Write a palette to `<config dir>/themes/<name>.toml`.
pub fn write_theme(paths: &Paths, palette: &Palette) -> std::io::Result<PathBuf> {
    let dir = theme_dir(paths);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.toml", palette.name));
    let serialized = toml::to_string_pretty(palette)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    std::fs::write(&path, serialized)?;
    Ok(path)
}

/// Return the next available custom theme name: `custom`, `custom-2`, `custom-3`, etc.
pub fn next_custom_theme_name(paths: &Paths) -> String {
    let dir = theme_dir(paths);
    let base = dir.join("custom.toml");
    if !base.exists() {
        return "custom".to_string();
    }
    let mut i = 2;
    loop {
        let name = format!("custom-{i}");
        let candidate = dir.join(format!("{name}.toml"));
        if !candidate.exists() {
            return name;
        }
        i += 1;
    }
}

#[cfg(test)]
#[path = "theme_tests.rs"]
mod theme_tests;
