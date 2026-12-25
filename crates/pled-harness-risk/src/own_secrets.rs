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
/// daemon's core, which registers them once at start.
static FILES: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());
/// The `<state_dir>/remotes` directories holding `<name>/remote-device.json` files.
static REMOTES_DIRS: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());

/// Record where the daemon of this process keeps its secrets (absolute paths).
pub fn register(files: impl IntoIterator<Item = PathBuf>) {
    *FILES.write().unwrap_or_else(|p| p.into_inner()) = files
        .into_iter()
        .map(|file| crate::paths::normalize(&file))
        .collect();
}

/// Record where the daemon keeps paired remote host identities (`<dir>/*/remote-device.json`).
pub fn register_remotes_dir(dir: PathBuf) {
    let mut dirs = REMOTES_DIRS.write().unwrap_or_else(|p| p.into_inner());
    let norm = crate::paths::normalize(&dir);
    if !dirs.contains(&norm) {
        dirs.push(norm);
    }
}

/// Whether `word` (split into `parts`) names one of Pled Harness's credential files.
pub(crate) fn is_own_secret(platform: Platform, word: &str, parts: &[&str]) -> bool {
    if by_layout(parts) {
        return true;
    }
    let files = FILES.read().unwrap_or_else(|p| p.into_inner());
    let remotes_dirs = REMOTES_DIRS.read().unwrap_or_else(|p| p.into_inner());
    if files.is_empty() && remotes_dirs.is_empty() {
        return false;
    }
    let home = ["HOME", "USERPROFILE"]
        .iter()
        .find_map(|var| std::env::var_os(var).filter(|value| !value.is_empty()))
        .map(PathBuf::from)
        .unwrap_or_default();
    by_location(platform, word, &files, &home)
        || by_remotes_dir(platform, word, &remotes_dirs, &home)
}

/// Whether `word` is a secret that attaching it to a message never hands over, so reading it
/// keeps asking: Pled Harness's own credential files ([`is_own_secret`]), anything under
/// `/proc` (`environ`, `mem`, `root/` and `fd/` links to anything else) and, on Windows, the
/// registry hives of the local accounts and `ntds.dit`.
pub fn is_never_attachable(word: &str) -> bool {
    is_never_attachable_on(Platform::host(), word)
}

/// [`is_never_attachable`] on `platform`.
pub fn is_never_attachable_on(platform: Platform, word: &str) -> bool {
    let folded;
    let (text, separators): (&str, &[char]) = if platform.is_windows() {
        folded = word.to_lowercase();
        (&folded, &['/', '\\'])
    } else {
        (word, &['/'])
    };
    let parts: Vec<&str> = text
        .split(separators)
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if platform.is_windows() {
        let hive = matches!(
            parts[..],
            [.., "system32", "config", "sam" | "security" | "system"]
        ) || parts.last() == Some(&"ntds.dit");
        if hive {
            return true;
        }
    } else if word.starts_with('/') && parts.first() == Some(&"proc") {
        return true;
    }
    is_own_secret(platform, word, &parts)
}

fn by_layout(parts: &[&str]) -> bool {
    matches!(
        parts,
        [.., "pled" | ".pled", "providers.toml" | "auth.json"]
            | [.., ".pled", "state", "auth.json"]
            | [.., "pled" | ".pled", "remote", "host.key" | "devices.json"]
            | [.., ".pled", "state", "remote", "host.key" | "devices.json"]
            | [.., "pled" | ".pled", "remotes", _, "remote-device.json"]
            | [.., ".pled", "state", "remotes", _, "remote-device.json"]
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

/// `word` resolves to `<remotes_dir>/<name>/remote-device.json` for a registered `remotes_dir`.
fn by_remotes_dir(platform: Platform, word: &str, remotes_dirs: &[PathBuf], home: &Path) -> bool {
    if remotes_dirs.is_empty() {
        return false;
    }
    if platform.is_windows() {
        let key = |text: &str| crate::paths::windows::resolve(text, Path::new(""), home).key;
        let folded = key(word);
        let absolute = folded.as_bytes().get(1) == Some(&b':') || folded.starts_with(r"\\");
        if !absolute || !folded.ends_with(r"\remote-device.json") {
            return false;
        }
        return remotes_dirs.iter().any(|dir| {
            let prefix = key(&dir.to_string_lossy());
            let prefix = prefix.trim_end_matches('\\');
            folded
                .strip_prefix(prefix)
                .and_then(|rest| rest.strip_prefix('\\'))
                .and_then(|rest| rest.strip_suffix(r"\remote-device.json"))
                .is_some_and(|name| !name.is_empty() && !name.contains('\\'))
        });
    }
    let path = crate::paths::expand(word, Path::new(""), home);
    if !path.is_absolute()
        || path.file_name().and_then(|n| n.to_str()) != Some("remote-device.json")
    {
        return false;
    }
    let Some(grandparent) = path.parent().and_then(Path::parent) else {
        return false;
    };
    remotes_dirs.iter().any(|dir| dir.as_path() == grandparent)
}

#[cfg(test)]
#[path = "own_secrets_tests.rs"]
mod own_secrets_tests;
