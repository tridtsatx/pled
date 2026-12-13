//! The Windows side of the target ladder ([`super::classify_target_on`]).
//!
//! A Windows path is one text key: native separators, no `\\?\` prefix, `.` and
//! `..` resolved, a MSYS `/c/x` rewritten to `C:\x`, case folded (NTFS is
//! case-insensitive). The spelling work is `pled_harness_types::paths`; this
//! module resolves against the working directory, expands the environment
//! variables a model writes (`%USERPROFILE%`, `$env:APPDATA`) and decides which
//! keys are protected. Everything is text work, so it runs on any host.

use std::path::{Path, PathBuf};

use pled_harness_types::paths::{is_model_absolute, model_to_native, path_key, strip_verbatim};

use super::{Glob, PROTECTED_STARTUP_FILES, ProtectedPaths, Resolved};

/// Directories of a drive that are never to be destroyed, with everything in
/// them. The drive letter is not fixed: Windows lives on `D:` as well.
const SYSTEM_DIRS: &[&str] = &[
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
];

/// Directories of a drive protected themselves, not what is in them (`/home`).
const SYSTEM_DIRS_EXACT: &[&str] = &["users"];

/// Under the user profile, where Pled keeps its own secrets, and the folder of
/// programs that run at login: protected with everything in them.
const PROFILE_DIRS: &[&str] = &[
    r"appdata\roaming\pled",
    r"appdata\local\pled",
    r"appdata\roaming\microsoft\windows\start menu\programs\startup",
];

/// Under the user profile, protected themselves (their files stay editable).
const PROFILE_DIRS_EXACT: &[&str] = &["appdata", r"appdata\roaming", r"appdata\local"];

/// PowerShell profiles run at every start of a shell, like `.bashrc`.
const PROFILE_FILES: &[&str] = &[
    r"documents\windowspowershell\microsoft.powershell_profile.ps1",
    r"documents\windowspowershell\profile.ps1",
    r"documents\powershell\microsoft.powershell_profile.ps1",
    r"documents\powershell\profile.ps1",
];

/// A resolved path: `shown` keeps the spelling's case for messages, `key` is
/// the case-folded form every comparison uses.
pub(crate) struct Win {
    pub(crate) shown: String,
    pub(crate) key: String,
}

/// Which registry hive a path or `reg` key names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hive {
    /// Machine-wide: `HKLM`, `HKCR`, `HKU`, `HKCC`.
    Machine,
    /// The user's own: `HKCU`.
    User,
}

/// The hive a registry hive name (`hklm`, `hkey_local_machine`) is.
pub(crate) fn hive_named(name: &str) -> Option<Hive> {
    match name.to_ascii_lowercase().as_str() {
        "hklm"
        | "hkey_local_machine"
        | "hkcr"
        | "hkey_classes_root"
        | "hku"
        | "hkey_users"
        | "hkcc"
        | "hkey_current_config" => Some(Hive::Machine),
        "hkcu" | "hkey_current_user" => Some(Hive::User),
        _ => None,
    }
}

/// The hive a PowerShell registry path (`HKLM:\Software`, `Registry::HKEY_…`)
/// names. A plain `hklm\x` is a directory, not a key.
pub(crate) fn registry_path_hive(path: &str) -> Option<Hive> {
    let lower = path.to_ascii_lowercase();
    let (rest, explicit) = match lower.strip_prefix("registry::") {
        Some(rest) => (rest, true),
        None => (lower.as_str(), false),
    };
    let end = rest.find(['\\', '/', ':']).unwrap_or(rest.len());
    let (head, tail) = rest.split_at(end);
    if !explicit && !tail.starts_with(':') {
        return None;
    }
    hive_named(head)
}

/// `path` expanded (tilde, known variables) and made absolute against `cwd`.
pub(crate) fn resolve(raw: &str, cwd: &Path, home: &Path) -> Win {
    locate(&expand(raw, home), cwd)
}

/// `raw` with `~` and the variables of [`value`] replaced.
pub(crate) fn expand(raw: &str, home: &Path) -> String {
    let home = native(home);
    let mut text = raw.to_string();
    if !home.is_empty() {
        if text == "~" {
            text.clone_from(&home);
        } else if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
            text = format!("{home}\\{rest}");
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find(['%', '$']) {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let replaced = variable(tail).and_then(|(name, len)| Some((value(name, &home)?, len)));
        match replaced {
            Some((value, len)) => {
                out.push_str(&value);
                rest = &tail[len..];
            }
            None => {
                out.push_str(&tail[..1]);
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The variable `text` starts with and its length: `%NAME%`, `$NAME`,
/// `${NAME}`, `$env:NAME`, `${env:NAME}`.
fn variable(text: &str) -> Option<(&str, usize)> {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    if let Some(body) = text.strip_prefix('%') {
        let end = body.find('%').filter(|end| *end > 0)?;
        let name = &body[..end];
        return name
            .chars()
            .all(|c| ident(c) || matches!(c, '(' | ')'))
            .then_some((name, end + 2));
    }
    let body = text.strip_prefix('$')?;
    if let Some(braced) = body.strip_prefix('{') {
        let end = braced.find('}')?;
        let name = braced[..end].strip_prefix_ci("env:");
        return Some((name, end + 3));
    }
    let body_name = body.strip_prefix_ci("env:");
    let skipped = body.len() - body_name.len();
    let len = body_name
        .find(|c: char| !ident(c))
        .unwrap_or(body_name.len());
    (len > 0).then_some((&body_name[..len], 1 + skipped + len))
}

/// `str::strip_prefix` that ignores ASCII case and keeps the text when the
/// prefix is absent.
trait StripPrefixCi {
    fn strip_prefix_ci(&self, prefix: &str) -> &str;
}

impl StripPrefixCi for str {
    fn strip_prefix_ci(&self, prefix: &str) -> &str {
        match self.get(..prefix.len()) {
            Some(head) if head.eq_ignore_ascii_case(prefix) => &self[prefix.len()..],
            _ => self,
        }
    }
}

/// What the variable `name` stands for, when it is one of the well-known ones
/// (the profile ones need the profile directory).
fn value(name: &str, home: &str) -> Option<String> {
    let profile = |sub: &str| (!home.is_empty()).then(|| format!("{home}\\{sub}"));
    match name.to_ascii_lowercase().as_str() {
        "userprofile" | "home" => (!home.is_empty()).then(|| home.to_string()),
        "appdata" => profile(r"AppData\Roaming"),
        "localappdata" => profile(r"AppData\Local"),
        "temp" | "tmp" => profile(r"AppData\Local\Temp"),
        "systemroot" | "windir" => Some(r"C:\Windows".to_string()),
        "systemdrive" => Some("C:".to_string()),
        "programfiles" => Some(r"C:\Program Files".to_string()),
        "programfiles(x86)" => Some(r"C:\Program Files (x86)".to_string()),
        "programdata" => Some(r"C:\ProgramData".to_string()),
        _ => None,
    }
}

/// `path` as native text.
fn native(path: &Path) -> String {
    strip_verbatim(model_to_native(&path.to_string_lossy(), true))
}

/// The absolute, normalised form of the already expanded `text`.
fn locate(text: &str, cwd: &Path) -> Win {
    let cwd_native = native(cwd);
    // MSYS `/c` is the root of drive C.
    let drive_root;
    let text = match text.as_bytes() {
        [b'/', letter] if letter.is_ascii_alphabetic() => {
            drive_root = format!("{}:\\", *letter as char);
            drive_root.as_str()
        }
        _ => text,
    };
    let joined = if registry_path_hive(text).is_some()
        || is_model_absolute(text, true)
        || text.starts_with('\\')
        || has_drive(text)
        || cwd_native.is_empty()
    {
        text.to_string()
    } else {
        format!("{cwd_native}\\{text}")
    };
    let native_text = model_to_native(&joined, true);
    // `\\?\C:\x` is `C:\x`; `\\?\Volume{..}` and `\\?\GLOBALROOT` name devices and
    // keep their prefix.
    let device = native_text.starts_with(r"\\?\")
        && !native_text.starts_with(r"\\?\UNC\")
        && !has_drive(&native_text[4..]);
    let shown = if device {
        normalise(&native_text, &cwd_native)
    } else {
        normalise(&strip_verbatim(native_text), &cwd_native)
    };
    let key = if device {
        shown.to_lowercase()
    } else {
        path_key(&shown, true).into_owned()
    };
    Win { shown, key }
}

/// `x:` starts the text.
fn has_drive(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// `native` with `.` and `..` resolved. The root is a drive (`C:`), a UNC
/// share (`\\server\share`) or, for a rooted path without a drive (`\x`), the
/// drive of `cwd`; a path with no root stays relative.
fn normalise(native: &str, cwd: &str) -> String {
    let (root, rest) = split_root(native, cwd);
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('\\').filter(|p| !p.is_empty() && *p != ".") {
        if part == ".." {
            if parts.last().is_some_and(|last| *last != "..") {
                parts.pop();
            } else if root.is_empty() {
                parts.push(part);
            }
        } else {
            parts.push(part);
        }
    }
    let tail = parts.join("\\");
    match (root.is_empty(), tail.is_empty()) {
        (true, _) => tail,
        (false, true) if root.ends_with(':') => format!("{root}\\"),
        (false, true) => root,
        (false, false) => format!("{root}\\{tail}"),
    }
}

/// `(root, rest)` of a native path.
fn split_root<'a>(native: &'a str, cwd: &str) -> (String, &'a str) {
    if let Some(unc) = native.strip_prefix(r"\\") {
        let mut names = unc.splitn(3, '\\');
        let server = names.next().unwrap_or("");
        return match names.next() {
            Some(share) => (format!(r"\\{server}\{share}"), names.next().unwrap_or("")),
            None => (format!(r"\\{server}"), ""),
        };
    }
    if has_drive(native) {
        return (native[..2].to_string(), &native[2..]);
    }
    if native.starts_with('\\') {
        // Rooted, no drive: the drive of the working directory.
        let drive = cwd.get(..2).filter(|d| d.as_bytes()[1] == b':');
        return (drive.unwrap_or("").to_string(), native);
    }
    (String::new(), native)
}

/// `key` is `root` or inside it. `root` is a directory key without a
/// trailing `\`, or a drive root (`c:\`), which holds the whole drive.
fn under(key: &str, root: &str) -> bool {
    if root.ends_with('\\') {
        return key.starts_with(root);
    }
    key.strip_prefix(root)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

fn is_drive_root(key: &str) -> bool {
    let bytes = key.as_bytes();
    bytes.len() == 3 && bytes[0].is_ascii_alphabetic() && &key[1..] == ":\\"
}

/// `\\server` or `\\server\share`: a whole machine or share.
fn is_unc_root(key: &str) -> bool {
    key.strip_prefix(r"\\")
        .is_some_and(|rest| rest.split('\\').filter(|p| !p.is_empty()).count() <= 2)
}

fn is_device(key: &str) -> bool {
    key.starts_with(r"\\.\") || key.starts_with(r"\\?\")
}

/// What follows `x:\` in a drive path.
fn on_drive(key: &str) -> Option<&str> {
    let bytes = key.as_bytes();
    (bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && &key[1..3] == ":\\").then(|| &key[3..])
}

/// A key that must never be destroyed: a drive, a share, a device, a Windows
/// system directory, a machine registry hive, a credential file, the user
/// profile and the places under it that hold credentials or code that runs at
/// login. `home` is the key of the user profile.
pub(crate) fn is_catastrophic(key: &str, home: Option<&str>) -> bool {
    if key.is_empty() {
        return false;
    }
    if is_drive_root(key)
        || is_unc_root(key)
        || is_device(key)
        || registry_path_hive(key) == Some(Hive::Machine)
    {
        return true;
    }
    // `Windows\Temp` is a temporary directory like `/tmp`, not the system.
    if let Some(rest) = on_drive(key)
        && !under(rest, r"windows\temp")
        && (SYSTEM_DIRS.iter().any(|dir| under(rest, dir)) || SYSTEM_DIRS_EXACT.contains(&rest))
    {
        return true;
    }
    if key
        .rsplit('\\')
        .next()
        .is_some_and(ProtectedPaths::is_credential_file_name)
    {
        return true;
    }
    home.is_some_and(|home| in_profile(key, home))
}

fn in_profile(key: &str, home: &str) -> bool {
    if key == home {
        return true;
    }
    let Some(rel) = key.strip_prefix(home).and_then(|r| r.strip_prefix('\\')) else {
        return false;
    };
    let unix_style = |sub: &&str| sub.replace('/', "\\").to_lowercase();
    ProtectedPaths::credential_subpaths()
        .iter()
        .chain(PROFILE_DIRS)
        .any(|dir| under(rel, dir))
        || ProtectedPaths::home_subpaths()
            .iter()
            .any(|sub| unix_style(sub) == rel)
        || PROFILE_DIRS_EXACT.contains(&rel)
        || PROFILE_FILES.contains(&rel)
        || PROTECTED_STARTUP_FILES.contains(&rel)
}

/// Temporary directories: the profile's `Temp` and the common ones of a drive.
fn is_temp(key: &str, home: Option<&str>) -> bool {
    if let Some(home) = home
        && under(key, &format!("{home}\\appdata\\local\\temp"))
    {
        return true;
    }
    on_drive(key).is_some_and(|rest| {
        ["windows\\temp", "temp", "tmp"]
            .iter()
            .any(|dir| under(rest, dir))
    })
}

fn parent_of(key: &str) -> Option<(String, &str)> {
    let (parent, name) = key.rsplit_once('\\')?;
    let parent = if parent.ends_with(':') {
        format!("{parent}\\")
    } else {
        parent.to_string()
    };
    Some((parent, name))
}

/// What the target ladder asks about a Windows target.
pub(super) fn resolved(raw: &str, cwd: &Path, home: &Path) -> Resolved {
    let expanded = expand(raw, home);
    let target = locate(&expanded, cwd);
    let key = target.key.as_str();
    let key_of = |path: &Path| resolve(&path.to_string_lossy(), Path::new(""), Path::new("")).key;
    let home_key = (!home.as_os_str().is_empty()).then(|| key_of(home));
    let cwd_key = (!cwd.as_os_str().is_empty()).then(|| key_of(cwd));
    let home_key = home_key.as_deref();
    let in_cwd = |key: &str| cwd_key.as_deref().is_some_and(|cwd| under(key, cwd));
    // The `?` of a verbatim prefix is no wildcard.
    let wildcard = target
        .shown
        .trim_start_matches(r"\\?\")
        .contains(['*', '?']);
    let glob = wildcard.then(|| {
        let parent = parent_of(key);
        Glob {
            protected_contents: parent
                .as_ref()
                .is_some_and(|(p, name)| *name == "*" && is_catastrophic(p, home_key)),
            bounded: parent.as_ref().is_some_and(|(p, _)| {
                !p.contains(['*', '?']) && (in_cwd(p) || is_temp(p, home_key))
            }),
        }
    });
    Resolved {
        catastrophic: is_catastrophic(key, home_key),
        glob,
        computed: expanded.contains(['$', '`', '%']),
        // Devices are part of `catastrophic` here.
        device: false,
        inside_cwd: in_cwd(key),
        temp: is_temp(key, home_key),
        shown: target.shown,
    }
}

/// `path` (a Windows path) as WSL sees it: `C:\Users\x` -> `/mnt/c/Users/x`.
/// A path that is not a drive path is returned as it is.
pub(super) fn to_wsl(path: &Path) -> PathBuf {
    let text = native(path);
    if !has_drive(&text) {
        return path.to_path_buf();
    }
    let drive = text[..1].to_ascii_lowercase();
    let rest = text[2..].replace('\\', "/");
    PathBuf::from(format!("/mnt/{drive}/{}", rest.trim_start_matches('/')))
}

/// Whether `path` (a Linux path in WSL) is a Windows location that must never
/// be destroyed: `/mnt/c/Windows`, `/mnt/c`, the user profile.
pub(super) fn mnt_is_catastrophic(path: &Path, home: &Path) -> bool {
    let text = path.to_string_lossy();
    let Some(rest) = text.strip_prefix("/mnt/") else {
        return false;
    };
    let (drive, tail) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    if drive.len() != 1 || !drive.as_bytes()[0].is_ascii_alphabetic() {
        return false;
    }
    let windows = format!("{drive}:{}", tail.replace('/', "\\"));
    let home_key = (!home.as_os_str().is_empty())
        .then(|| resolve(&home.to_string_lossy(), Path::new(""), Path::new("")).key);
    let key = resolve(&windows, Path::new(""), Path::new("")).key;
    is_catastrophic(&key, home_key.as_deref())
}

#[cfg(test)]
#[path = "windows_tests.rs"]
mod windows_tests;
