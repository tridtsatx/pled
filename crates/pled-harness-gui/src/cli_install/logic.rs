//! The platform-independent half of installing the `pled` command: recognising an app bundle,
//! where the command may already live, what a link found there means, and the quoting of the
//! administrator-privileges script. No I/O except `classify`, which only looks at the file system.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[cfg(all(test, unix))]
#[path = "logic_tests.rs"]
mod logic_tests;

/// The system-wide place of the command; usually needs an administrator.
pub const SYSTEM_LINK: &str = "/usr/local/bin/pled";
/// The line that puts the per-user fallback directory on `PATH`.
pub const USER_PATH_LINE: &str = r#"export PATH="$HOME/.local/bin:$PATH""#;

/// Whether `exe` is the executable of an app bundle: `<Name>.app/Contents/MacOS/<binary>`.
pub fn is_bundle_binary(exe: &Path) -> bool {
    let mut up = exe.ancestors().skip(1);
    let dir =
        |name: &str, got: Option<&Path>| got.and_then(Path::file_name) == Some(OsStr::new(name));
    dir("MacOS", up.next())
        && dir("Contents", up.next())
        && up
            .next()
            .and_then(Path::extension)
            .is_some_and(|ext| ext == "app")
}

/// The user-only link of the fallback: `<home>/.local/bin/pled`.
pub fn user_link(home: &Path) -> PathBuf {
    home.join(".local/bin/pled")
}

/// Every place a `pled` link of ours may be: the two known links first, then each `PATH` entry.
/// A Finder-launched app has a minimal `PATH`, hence the known places are listed explicitly.
/// De-duplicated, order kept.
pub fn candidate_links(path_var: Option<&OsStr>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = vec![PathBuf::from(SYSTEM_LINK)];
    out.extend(home.map(user_link));
    if let Some(path_var) = path_var {
        out.extend(
            std::env::split_paths(path_var)
                .filter(|dir| dir.is_absolute())
                .map(|dir| dir.join("pled")),
        );
    }
    let mut seen = Vec::with_capacity(out.len());
    out.retain(|p| {
        let fresh = !seen.contains(p);
        if fresh {
            seen.push(p.clone());
        }
        fresh
    });
    out
}

/// What sits at one candidate path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// Resolves to this bundle's binary; `symlink` is false for the binary itself (a `PATH`
    /// entry that is the bundle's own `Contents/MacOS`), which must never be deleted.
    Ours { path: PathBuf, symlink: bool },
    /// Some other `pled` (another install, a build from source).
    Other(PathBuf),
}

/// Looks at `link`: nothing there or a dangling link is `None` (it can be replaced), a link that
/// resolves to `bundle_bin` is ours, anything else is another `pled`.
pub fn classify(link: &Path, bundle_bin: &Path) -> Option<Entry> {
    let symlink = std::fs::symlink_metadata(link).ok()?.is_symlink();
    let resolved = std::fs::canonicalize(link).ok()?;
    let ours = std::fs::canonicalize(bundle_bin).is_ok_and(|bin| bin == resolved);
    Some(if ours {
        Entry::Ours {
            path: link.to_path_buf(),
            symlink,
        }
    } else {
        Entry::Other(link.to_path_buf())
    })
}

/// Where the command stands for this bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliStatus {
    /// Reachable and pointing at this bundle; `links` are the symlinks that can be removed.
    Installed {
        at: PathBuf,
        links: Vec<PathBuf>,
    },
    /// A different `pled` is already there; it is left alone.
    Other(PathBuf),
    Missing,
}

/// The status from what was found at the candidate paths (in candidate order).
pub fn status_from(entries: Vec<Entry>) -> CliStatus {
    let links: Vec<PathBuf> = entries
        .iter()
        .filter_map(|e| match e {
            Entry::Ours {
                path,
                symlink: true,
            } => Some(path.clone()),
            Entry::Ours { .. } | Entry::Other(_) => None,
        })
        .collect();
    let ours = entries.iter().find_map(|e| match e {
        Entry::Ours { path, .. } => Some(path.clone()),
        Entry::Other(_) => None,
    });
    if let Some(at) = ours {
        return CliStatus::Installed { at, links };
    }
    entries
        .into_iter()
        .find_map(|e| match e {
            Entry::Other(path) => Some(CliStatus::Other(path)),
            Entry::Ours { .. } => None,
        })
        .unwrap_or(CliStatus::Missing)
}

/// Whether the first-launch offer is shown: from a bundle, never answered, nothing there yet.
pub fn should_offer(offered_before: bool, status: &CliStatus) -> bool {
    !offered_before && matches!(status, CliStatus::Missing)
}

/// `s` as one word for `sh`: single quotes, with each inner `'` as `'\''`.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// `s` as an AppleScript string literal: `\` and `"` escaped, control characters spelled out.
pub fn applescript_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str(r"\\"),
            '"' => out.push_str(r#"\""#),
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            '\t' => out.push_str(r"\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The AppleScript that runs `shell` as an administrator (the system's password prompt).
fn admin_script(shell: &str) -> String {
    format!(
        "do shell script {} with administrator privileges",
        applescript_quote(shell)
    )
}

/// The script that links `bin` at `link`, creating the directory first. `-n`: a link that
/// already points at a directory is replaced, not entered.
pub fn admin_install_script(bin: &Path, link: &Path) -> Option<String> {
    let dir = sh_quote(link.parent()?.to_str()?);
    Some(admin_script(&format!(
        "mkdir -p {dir} && ln -sfn {} {}",
        sh_quote(bin.to_str()?),
        sh_quote(link.to_str()?)
    )))
}

/// The script that deletes the link `link` (`rm -f` of one path, never recursive).
pub fn admin_remove_script(link: &Path) -> Option<String> {
    Some(admin_script(&format!("rm -f {}", sh_quote(link.to_str()?))))
}

/// How an `osascript` run that failed is told apart: the person closing the password prompt
/// (error -128, "User canceled.") is not an error.
pub fn osascript_cancelled(stderr: &str) -> bool {
    stderr.contains("(-128)") || stderr.contains("User canceled")
}
