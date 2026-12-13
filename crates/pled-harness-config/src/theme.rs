//! Desktop theme files and compatibility with the former shared theme key.

use std::path::PathBuf;

use crate::Paths;

/// Names reserved by older builds that have no matching desktop theme.
pub fn is_retired_palette(name: &str) -> bool {
    matches!(name, "nord" | "titanium" | "gruvbox-dark")
}

/// Older configs stored desktop theme IDs under `theme.name` too. Keep the
/// user's choice in memory without rewriting their file or overriding `gui.theme`.
pub(crate) fn migrate_shared_name(table: &mut toml::Table) {
    if let Some(toml::Value::Table(theme)) = table.remove("theme")
        && let Some(name) = theme
            .get("name")
            .and_then(toml::Value::as_str)
            .map(str::trim)
        && !name.is_empty()
        && !is_retired_palette(name)
        && let Some(gui) = table
            .entry("gui")
            .or_insert_with(|| toml::Value::Table(toml::Table::new()))
            .as_table_mut()
    {
        gui.entry("theme")
            .or_insert_with(|| toml::Value::String(name.to_owned()));
    }
}

/// Directory for user themes: `<config dir>/themes`.
pub fn theme_dir(paths: &Paths) -> PathBuf {
    paths
        .config_file
        .parent()
        .map(|p| p.join("themes"))
        .unwrap_or_else(|| PathBuf::from("themes"))
}
