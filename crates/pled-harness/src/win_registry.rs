//! The per-user registry keys `pled windows-integration` writes, all under
//! `HKEY_CURRENT_USER` (no admin): the user PATH, the `pled://` handler and the
//! "Installed apps" entry.

use std::io::ErrorKind;
use std::path::Path;

use anyhow::anyhow;
use pled_harness_i18n::t;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, RegType};
use winreg::{RegKey, RegValue};

use super::win_values::{
    self, ENV_KEY, PRODUCT, UNINSTALL_KEY, URL_KEY, Value, uninstall_values, url_command,
};

fn failed(key: &str, err: std::io::Error) -> anyhow::Error {
    anyhow!(t!(
        "win-integration-registry-failed",
        key = key,
        error = err.to_string()
    ))
}

fn create(path: &str) -> anyhow::Result<RegKey> {
    RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(path)
        .map(|(key, _)| key)
        .map_err(|err| failed(path, err))
}

/// Deletes `path` and everything under it; `false` when it was not there.
fn delete_tree(path: &str) -> anyhow::Result<bool> {
    match RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
        Err(err) => Err(failed(path, err)),
    }
}

/// Changes the user PATH with `edit` (`None`: nothing to change); returns whether it
/// changed. The value keeps its kind: a `REG_EXPAND_SZ` PATH (the Windows default) stays
/// one, so its `%VAR%` entries keep working.
fn edit_path(edit: impl Fn(&str) -> Option<String>) -> anyhow::Result<bool> {
    let key = create(ENV_KEY)?;
    let (current, kind) = match key.get_raw_value("Path") {
        Ok(value) => (decode(&value.bytes), value.vtype),
        Err(err) if err.kind() == ErrorKind::NotFound => (String::new(), RegType::REG_EXPAND_SZ),
        Err(err) => return Err(failed(ENV_KEY, err)),
    };
    let Some(next) = edit(&current) else {
        return Ok(false);
    };
    let value = RegValue {
        bytes: encode(&next).into(),
        vtype: kind,
    };
    key.set_raw_value("Path", &value)
        .map_err(|err| failed(ENV_KEY, err))?;
    Ok(true)
}

/// Puts `dir` in front of the user PATH; returns whether it changed.
pub fn add_to_path(dir: &Path) -> anyhow::Result<bool> {
    let dir = dir.display().to_string();
    edit_path(|current| win_values::with_entry(current, &dir))
}

/// Takes `dir` out of the user PATH; returns whether it changed.
pub fn remove_from_path(dir: &Path) -> anyhow::Result<bool> {
    let dir = dir.display().to_string();
    edit_path(|current| win_values::without_entry(current, &dir))
}

/// Makes `pled://` links run `"<exe>" open-url "%1"`.
pub fn register_links(exe: &Path) -> anyhow::Result<()> {
    let set = |path: &str, name: &str, value: &str| {
        create(path)?
            .set_value(name, &value)
            .map_err(|err| failed(path, err))
    };
    set(URL_KEY, "", &format!("URL:{PRODUCT}"))?;
    set(URL_KEY, "URL Protocol", "")?;
    set(
        &format!(r"{URL_KEY}\DefaultIcon"),
        "",
        &win_values::icon(exe),
    )?;
    set(
        &format!(r"{URL_KEY}\shell\open\command"),
        "",
        &url_command(exe),
    )
}

/// Removes the `pled://` handler; `false` when there was none.
pub fn remove_links() -> anyhow::Result<bool> {
    delete_tree(URL_KEY)
}

/// Writes the "Installed apps" entry.
pub fn register_uninstall(exe: &Path, version: &str, size_kib: u32) -> anyhow::Result<()> {
    let key = create(UNINSTALL_KEY)?;
    for (name, value) in uninstall_values(exe, version, size_kib) {
        match value {
            Value::Text(text) => key.set_value(name, &text),
            Value::Number(number) => key.set_value(name, &number),
        }
        .map_err(|err| failed(UNINSTALL_KEY, err))?;
    }
    Ok(())
}

/// After a self-update replaced the exe: points the "Installed apps" entry's `DisplayVersion`
/// at `version`. One registry read; `false` when there is no entry or it is current.
pub fn refresh_display_version(version: &str) -> anyhow::Result<bool> {
    let key = match RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(UNINSTALL_KEY, KEY_READ | KEY_SET_VALUE)
    {
        Ok(key) => key,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(failed(UNINSTALL_KEY, err)),
    };
    let recorded = key.get_value::<String, _>("DisplayVersion").ok();
    if !win_values::display_version_is_stale(recorded.as_deref(), version) {
        return Ok(false);
    }
    key.set_value("DisplayVersion", &version)
        .map_err(|err| failed(UNINSTALL_KEY, err))?;
    Ok(true)
}

/// Removes the "Installed apps" entry; `false` when there was none.
pub fn remove_uninstall() -> anyhow::Result<bool> {
    delete_tree(UNINSTALL_KEY)
}

/// A registry string: UTF-16LE, its trailing NULs dropped.
fn decode(bytes: &[u8]) -> String {
    let mut units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    while units.last() == Some(&0) {
        units.pop();
    }
    String::from_utf16_lossy(&units)
}

/// [`decode`] backwards, NUL-terminated.
fn encode(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}
