//! Pled Harness's own credential files — `providers.toml` (API keys) and the login
//! store `auth.json` — are secret reads, like `.env` and `~/.ssh`.
//!
//! Either rule makes a word one of them:
//! - by layout: the file directly under a `pled` / `.pled` directory, where
//!   every default layout keeps it (`~/.config/pled/providers.toml`,
//!   `$XDG_CONFIG_HOME/pled/…`, `~/.local/state/pled/auth.json`,
//!   `~/.pled/state/auth.json`, `%APPDATA%\Pled\providers.toml`,
//!   `%LOCALAPPDATA%\Pled\auth.json`: on Windows the word is split at `\` too
//!   and read in lower case, so the same rule covers them);
//! - by location: one of the files the daemon of this process really uses,
//!   which it [`register`]s at start — a `PLED_HOME` or `PLED_CONFIG`
//!   anywhere included.
//!
//! `config.toml` holds no secret and stays an ordinary read.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use crate::Platform;

/// The credential files of the daemon running in this process. Owner: that
/// daemon's core, which registers them once at start; cap: its two files.
static FILES: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());

/// Record where the daemon of this process keeps its secrets (absolute paths).
pub fn register(files: impl IntoIterator<Item = PathBuf>) {
    *FILES.write().unwrap_or_else(|p| p.into_inner()) = files
        .into_iter()
        .map(|file| crate::paths::normalize(&file))
        .collect();
}

/// Whether `word` (split into `parts`) names one of Pled Harness's credential files.
pub(crate) fn is_own_secret(platform: Platform, word: &str, parts: &[&str]) -> bool {
    if by_layout(parts) {
        return true;
    }
    let files = FILES.read().unwrap_or_else(|p| p.into_inner());
    if files.is_empty() {
        return false;
    }
    let home = ["HOME", "USERPROFILE"]
        .iter()
        .find_map(|var| std::env::var_os(var).filter(|value| !value.is_empty()))
        .map(PathBuf::from)
        .unwrap_or_default();
    by_location(platform, word, &files, &home)
}

fn by_layout(parts: &[&str]) -> bool {
    matches!(
        parts,
        [.., "pled" | ".pled", "providers.toml" | "auth.json"]
            | [.., ".pled", "state", "auth.json"]
    )
}

/// `word` with `~` / `$HOME` expanded is one of `files`. A relative word is
/// judged by layout alone: there is no working directory to resolve it from.
fn by_location(platform: Platform, word: &str, files: &[PathBuf], home: &Path) -> bool {
    if files.is_empty() {
        return false;
    }
    if platform.is_windows() {
        let key = |text: &str| crate::paths::windows::resolve(text, Path::new(""), home).key;
        let word = key(word);
        let absolute = word.as_bytes().get(1) == Some(&b':') || word.starts_with(r"\\");
        return absolute
            && files
                .iter()
                .any(|file| key(&file.to_string_lossy()) == word);
    }
    let path = crate::paths::expand(word, Path::new(""), home);
    path.is_absolute() && files.contains(&path)
}

#[cfg(test)]
#[path = "own_secrets_tests.rs"]
mod own_secrets_tests;
