//! MSYS / Git-Bash paths as models write them, made native, the way MSYS does it.
//!
//! Two forms, only on Windows:
//! - a drive path `/c/Users/x` → `C:\Users\x`, when the drive exists. A bare `/c` is a drive
//!   only where the word must be a path (`cd /c`): elsewhere it is an option (`cmd /c`).
//! - `/tmp` and `/tmp/...` → the user's temporary directory (`%TEMP%`, as MSYS mounts it).
//!
//! The shell maps the paths it opens itself through [`PathMap`] (`cd`, redirections,
//! `source`, `test -e`, a command named by path); the builtins map their operands with
//! [`native_arg`]; programs get [`native_program_arg`], which also maps the value of
//! `--opt=/tmp/x` and `NAME=/tmp/x`, as MSYS does for the programs it starts. A word is
//! mapped only when it is such a path as a whole: no whitespace, and nothing before the
//! `/` but an option or a variable name and `=`. Like MSYS this can still catch a lone
//! `/c/` regex argument; a quoted awk program (`'/c/ {print}'`) has a space and is left
//! alone.
//!
//! `/dev/null`, `/dev/zero`, `/dev/random` and `/dev/urandom` are devices the shell
//! emulates ([`PathMap`]); `/dev/stdin`, `/dev/stdout`, `/dev/stderr` and `/dev/fd/N` the
//! shell resolves itself.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use brush_core::extensions::{Device, MappedPath, PathMapper};

/// `arg` with a MSYS form made native, when this is Windows (and a drive, when it exists).
/// `bare_drive` also accepts `/c` alone.
pub fn native_arg(arg: &str, bare_drive: bool) -> Cow<'_, str> {
    if !cfg!(windows) {
        return Cow::Borrowed(arg);
    }
    match msys_to_native(arg, bare_drive, temp_dir(), drive_exists) {
        Some(native) => Cow::Owned(native),
        None => Cow::Borrowed(arg),
    }
}

/// [`native_arg`] for an argument of a program: also the value of `--opt=PATH`,
/// `-opt=PATH` and `NAME=PATH`.
pub fn native_program_arg(arg: &str) -> Cow<'_, str> {
    if !cfg!(windows) {
        return Cow::Borrowed(arg);
    }
    match program_arg_to_native(arg, temp_dir(), drive_exists) {
        Some(native) => Cow::Owned(native),
        None => Cow::Borrowed(arg),
    }
}

/// The native form of a whole-word MSYS path, given the temporary directory and which
/// drives exist. Pure text work, on every OS.
pub fn msys_to_native(
    arg: &str,
    bare_drive: bool,
    temp: &Path,
    drive_exists: impl Fn(char) -> bool,
) -> Option<String> {
    if let Some(native) = tmp_path(arg, temp) {
        return Some(native);
    }
    match drive_path(arg, bare_drive) {
        Some((drive, native)) if drive_exists(drive) => Some(native),
        Some(_) | None => None,
    }
}

/// [`msys_to_native`] for a program argument: the whole word, or the value after the `=`
/// of `--opt=`, `-opt=` or `NAME=`.
pub fn program_arg_to_native(
    arg: &str,
    temp: &Path,
    drive_exists: impl Fn(char) -> bool,
) -> Option<String> {
    if let Some(native) = msys_to_native(arg, false, temp, &drive_exists) {
        return Some(native);
    }
    let (key, value) = arg.split_once('=')?;
    if !(is_option(key) || is_name(key)) {
        return None;
    }
    let value = msys_to_native(value, false, temp, &drive_exists)?;
    Some(format!("{key}={value}"))
}

/// `--opt`, `-opt`: dashes, then a letter or digit, then letters, digits, `-` and `_`.
fn is_option(key: &str) -> bool {
    let body = key.trim_start_matches('-');
    let dashes = key.len() - body.len();
    (1..=2).contains(&dashes)
        && body
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && body
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A shell variable name.
fn is_name(key: &str) -> bool {
    let mut chars = key.chars();
    chars
        .next()
        .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

/// `/tmp` or `/tmp/...` (no whitespace) under `temp`, with native separators.
pub fn tmp_path(arg: &str, temp: &Path) -> Option<String> {
    let rest = arg.strip_prefix("/tmp")?;
    if !(rest.is_empty() || rest.starts_with('/')) || arg.chars().any(char::is_whitespace) {
        return None;
    }
    let temp = temp.to_string_lossy();
    let temp = temp.trim_end_matches(['\\', '/']);
    Some(format!("{temp}{}", rest.replace('/', "\\")))
}

/// The drive letter and native form of `arg` when it is a MSYS drive path. Pure text work,
/// on every OS.
pub fn drive_path(arg: &str, bare_drive: bool) -> Option<(char, String)> {
    let bytes = arg.as_bytes();
    let drive = *bytes.get(1)?;
    let is_drive = bytes[0] == b'/'
        && drive.is_ascii_alphabetic()
        && match bytes.get(2) {
            Some(b'/') => true,
            None => bare_drive,
            Some(_) => false,
        };
    if !is_drive || arg.chars().any(char::is_whitespace) {
        return None;
    }
    let drive = char::from(drive).to_ascii_uppercase();
    let native = if arg.len() == 2 {
        format!("{drive}:\\")
    } else {
        pled_harness_types::paths::model_to_native(arg, true)
    };
    Some((drive, native))
}

/// The device the shell emulates for `path`, on every OS (the shell maps it only on
/// Windows, where these files do not exist).
pub fn device(path: &str) -> Option<Device> {
    match path {
        "/dev/null" => Some(Device::Null),
        "/dev/zero" => Some(Device::Zero),
        "/dev/random" | "/dev/urandom" => Some(Device::Random),
        _ => None,
    }
}

fn drive_exists(drive: char) -> bool {
    Path::new(&format!("{drive}:\\")).is_dir()
}

/// The user's temporary directory, read once: MSYS fixes its `/tmp` mount at start too.
fn temp_dir() -> &'static Path {
    static TEMP: OnceLock<PathBuf> = OnceLock::new();
    TEMP.get_or_init(std::env::temp_dir)
}

/// The paths the shell resolves itself, mapped as this module describes; on Windows only.
#[derive(Clone, Default)]
pub(crate) struct PathMap;

impl PathMapper for PathMap {
    fn map_path<'a>(&self, path: &'a Path) -> MappedPath<'a> {
        if !cfg!(windows) {
            return MappedPath::Path(Cow::Borrowed(path));
        }
        let Some(text) = path.to_str() else {
            return MappedPath::Path(Cow::Borrowed(path));
        };
        if let Some(device) = device(text) {
            return MappedPath::Device(device);
        }
        match msys_to_native(text, true, temp_dir(), drive_exists) {
            Some(native) => MappedPath::Path(Cow::Owned(PathBuf::from(native))),
            None => MappedPath::Path(Cow::Borrowed(path)),
        }
    }
}

#[cfg(test)]
#[path = "msys_tests.rs"]
mod msys_tests;
