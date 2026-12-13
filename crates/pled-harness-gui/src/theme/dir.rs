//! The themes directory (`<config dir>/themes`): reading, listing and writing theme files.
//!
//! Listing reads only each file's `[meta]` table and keeps nothing: the picker asks again when it
//! opens, so no parsed document or theme outlives the call.

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use pled_harness_config::Paths;

use super::ThemeMode;
use super::doc::{read_meta, valid_theme_id};
use super::error::{Diagnostic, ThemeError};
use super::resolve::ThemeSource;
use super::{DARK_THEME_ID, LIGHT_THEME_ID};

/// A theme file larger than this is rejected unread (a theme is a few kilobytes).
pub const MAX_THEME_FILE_BYTES: u64 = 256 * 1024;
/// Most theme files the picker lists.
pub const MAX_LISTED_THEMES: usize = 128;

/// One entry of the theme picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeListing {
    /// File stem (or builtin name); what `gui.theme` stores.
    pub id: String,
    /// Display name from `[meta] name`.
    pub label: String,
    pub appearance: Option<ThemeMode>,
    pub builtin: bool,
    /// Why the file cannot be used, when it cannot.
    pub error: Option<String>,
}

/// The directory holding user theme files.
#[derive(Clone, Debug)]
pub struct ThemeDir {
    dir: PathBuf,
}

impl ThemeDir {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// `<config dir>/themes` for `paths`.
    pub fn for_paths(paths: &Paths) -> Self {
        Self::new(pled_harness_config::theme_dir(paths))
    }

    pub fn path(&self) -> &Path {
        &self.dir
    }

    fn file(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.toml"))
    }

    /// Builtins first, then every valid `*.toml` by name. Reads only `[meta]` of each file.
    pub fn list(&self) -> Vec<ThemeListing> {
        let mut listings = vec![
            ThemeListing {
                id: DARK_THEME_ID.to_owned(),
                label: "Graphite".to_owned(),
                appearance: Some(ThemeMode::Dark),
                builtin: true,
                error: None,
            },
            ThemeListing {
                id: LIGHT_THEME_ID.to_owned(),
                label: "Pled Light".to_owned(),
                appearance: Some(ThemeMode::Light),
                builtin: true,
                error: None,
            },
        ];
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return listings;
        };
        let mut ids: Vec<String> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let stem = path.file_stem()?.to_str()?;
                (path.extension().is_some_and(|ext| ext == "toml") && valid_theme_id(stem))
                    .then(|| stem.to_owned())
            })
            .filter(|id| super::resolve::builtin(id).is_none())
            .collect();
        ids.sort();
        ids.truncate(MAX_LISTED_THEMES);
        for id in ids {
            let file = format!("{id}.toml");
            let listing = match self.read(&id) {
                Ok(Some(text)) => match read_meta(&file, &text) {
                    Ok(Some(meta)) => ThemeListing {
                        label: meta.name.unwrap_or_else(|| id.clone()),
                        appearance: meta.appearance,
                        id,
                        builtin: false,
                        error: None,
                    },
                    // A terminal palette: not ours.
                    Ok(None) => continue,
                    Err(error) => broken(id, &error),
                },
                Ok(None) => continue,
                Err(error) => broken(id, &error),
            };
            listings.push(listing);
        }
        listings
    }

    /// Writes `<id>.toml` atomically (temp file, then rename) so a watcher never sees a half file.
    pub fn write(&self, id: &str, text: &str) -> Result<PathBuf, ThemeError> {
        if !valid_theme_id(id) {
            return Err(ThemeError::BadName(id.to_owned()));
        }
        let path = self.file(id);
        let write_err = |source| ThemeError::Write {
            path: path.display().to_string(),
            source,
        };
        fs::create_dir_all(&self.dir).map_err(write_err)?;
        let temp = self.dir.join(format!("{id}.toml.tmp"));
        fs::write(&temp, text).map_err(write_err)?;
        fs::rename(&temp, &path).map_err(write_err)?;
        Ok(path)
    }

    /// `base`, or `base-2`, `base-3`, ... when that name is taken by a file or a builtin.
    pub fn unused_id(&self, base: &str) -> String {
        let taken = |id: &str| super::resolve::builtin(id).is_some() || self.file(id).exists();
        if !taken(base) {
            return base.to_owned();
        }
        (2..1000)
            .map(|n| format!("{base}-{n}"))
            .find(|id| !taken(id))
            .unwrap_or_else(|| format!("{base}-copy"))
    }
}

fn broken(id: String, error: &ThemeError) -> ThemeListing {
    ThemeListing {
        label: id.clone(),
        id,
        appearance: None,
        builtin: false,
        error: Some(error.to_string()),
    }
}

impl ThemeSource for ThemeDir {
    fn read(&self, id: &str) -> Result<Option<String>, ThemeError> {
        let path = self.file(id);
        let file = match fs::File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(ThemeError::Read {
                    path: path.display().to_string(),
                    source,
                });
            }
        };
        let mut text = String::new();
        file.take(MAX_THEME_FILE_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(|source| ThemeError::Read {
                path: path.display().to_string(),
                source,
            })?;
        if text.len() as u64 > MAX_THEME_FILE_BYTES {
            return Err(ThemeError::Invalid(vec![Diagnostic::file_level(
                &format!("{id}.toml"),
                format!("file is larger than {} KiB", MAX_THEME_FILE_BYTES / 1024),
            )]));
        }
        Ok(Some(text))
    }
}

#[cfg(test)]
#[path = "dir_tests.rs"]
mod dir_tests;
