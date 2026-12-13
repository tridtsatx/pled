//! What `pled windows-integration` writes into Windows, as plain values: the key names, the
//! user PATH edits, the registry values and the script that deletes `pled.exe` after it
//! exits. Pure, so it is tested on every OS; [`super::win_registry`] and
//! [`super::win_shell`] apply it.

use std::path::Path;

/// The Start-menu shortcut, in the user's Programs folder.
pub const SHORTCUT: &str = "Pled Harness.lnk";
/// `HKCU\Software\Classes\pled`: the per-user `pled://` URL handler.
pub const URL_KEY: &str = r"Software\Classes\pled";
/// The "Installed apps" entry.
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\PledHarness";
/// The user environment, `HKCU\Environment`.
pub const ENV_KEY: &str = "Environment";
/// The product name Windows shows.
pub const PRODUCT: &str = "Pled Harness";
pub const PUBLISHER: &str = "Pled";
/// The per-user data dir name under `%APPDATA%` and `%LOCALAPPDATA%` (pled-harness-config).
pub const DATA_DIR: &str = "Pled";

/// `current` with `dir` in front, or `None` when it is already there. Entries compare
/// case-insensitively and without a trailing `\`, as Windows resolves them; everything else
/// is kept as written, so an uninstall gives back the PATH the install found.
pub fn with_entry(current: &str, dir: &str) -> Option<String> {
    if current.split(';').any(|part| same_dir(part, dir)) {
        return None;
    }
    Some(if current.is_empty() {
        dir.to_owned()
    } else {
        format!("{dir};{current}")
    })
}

/// `current` without `dir`, or `None` when it was not there.
pub fn without_entry(current: &str, dir: &str) -> Option<String> {
    let parts: Vec<&str> = current.split(';').collect();
    let kept: Vec<&str> = parts
        .iter()
        .copied()
        .filter(|part| !same_dir(part, dir))
        .collect();
    (kept.len() < parts.len()).then(|| kept.join(";"))
}

fn same_dir(a: &str, b: &str) -> bool {
    !a.is_empty()
        && a.trim_end_matches(['\\', '/'])
            .eq_ignore_ascii_case(b.trim_end_matches(['\\', '/']))
}

/// The command of the `pled://` handler: `"<exe>" open-url "%1"`.
pub fn url_command(exe: &Path) -> String {
    format!("\"{}\" open-url \"%1\"", exe.display())
}

/// The icon reference Windows reads: the first icon of `exe`.
pub fn icon(exe: &Path) -> String {
    format!("{},0", exe.display())
}

/// A registry value of the uninstall entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Number(u32),
}

/// The values of the "Installed apps" entry for `exe` at `version`; `size_kib` is the size
/// Windows shows. Uninstalling runs `exe` itself.
pub fn uninstall_values(exe: &Path, version: &str, size_kib: u32) -> Vec<(&'static str, Value)> {
    let dir = exe.parent().unwrap_or(exe);
    vec![
        ("DisplayName", Value::Text(PRODUCT.to_owned())),
        ("DisplayVersion", Value::Text(version.to_owned())),
        ("Publisher", Value::Text(PUBLISHER.to_owned())),
        ("DisplayIcon", Value::Text(icon(exe))),
        ("InstallLocation", Value::Text(dir.display().to_string())),
        (
            "UninstallString",
            Value::Text(format!(
                "\"{}\" windows-integration uninstall",
                exe.display()
            )),
        ),
        ("NoModify", Value::Number(1)),
        ("NoRepair", Value::Number(1)),
        ("EstimatedSize", Value::Number(size_kib)),
    ]
}

/// Whether the "Installed apps" entry's recorded `DisplayVersion` must be rewritten for this
/// build: an entry exists (`recorded` is `Some`; no entry means the exe was never installed
/// through `windows-integration`, and starting it must not create one) and names another
/// version, as after a self-update replaced the exe.
pub fn display_version_is_stale(recorded: Option<&str>, current: &str) -> bool {
    recorded.is_some_and(|recorded| recorded != current)
}

/// Bytes as Windows' `EstimatedSize` wants them: KiB, rounded up.
pub fn size_kib(bytes: u64) -> u32 {
    u32::try_from(bytes.div_ceil(1024)).unwrap_or(u32::MAX)
}

/// A file name the install or an update leaves behind when cut short
/// (`.pled-install-*` from install.ps1, `.pled-update-*` from pled-harness-update).
pub fn is_leftover_download(name: &str) -> bool {
    name.starts_with(".pled-install-") || name.starts_with(".pled-update-")
}

/// The PowerShell command that deletes `files` once the processes `pids` (the uninstaller,
/// which cannot delete its own running exe, and the daemon it stopped) have exited, then
/// `dir` when nothing else is left in it. Cmdlets only: it also runs where PowerShell is in
/// ConstrainedLanguage mode.
pub fn cleanup_script(pids: &[u32], files: &[&Path], dir: &Path) -> String {
    let mut script = String::new();
    for pid in pids {
        // One call per pid: an exited one fails alone instead of cutting the wait short.
        script.push_str(&format!(
            "Wait-Process -Id {pid} -ErrorAction SilentlyContinue; "
        ));
    }
    for file in files {
        script.push_str(&format!(
            "Remove-Item -LiteralPath {} -Force -ErrorAction SilentlyContinue; ",
            quote(file)
        ));
    }
    let dir = quote(dir);
    script.push_str(&format!(
        "if (-not (Get-ChildItem -LiteralPath {dir} -Force -ErrorAction SilentlyContinue)) \
         {{ Remove-Item -LiteralPath {dir} -Force -ErrorAction SilentlyContinue }}"
    ));
    script
}

/// `path` as a single-quoted PowerShell string.
fn quote(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "''"))
}

#[cfg(test)]
#[path = "win_values_tests.rs"]
mod win_values_tests;
