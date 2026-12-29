//! The `pled` command for people who got Pled from the macOS disk image: a link to the binary
//! inside the app bundle, in `/usr/local/bin` (needs an administrator) or, as the fallback,
//! `~/.local/bin`. Detection and quoting are pure ([`logic`]); the file-system work here is
//! blocking, so the callers run it on a background thread.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

mod logic;

pub use logic::{CliStatus, SYSTEM_LINK, USER_PATH_LINE, should_offer};
use logic::{
    admin_install_script, admin_remove_script, candidate_links, classify, osascript_cancelled,
    status_from, user_link,
};

#[cfg(all(test, unix))]
#[path = "ops_tests.rs"]
mod ops_tests;

/// What an install ended in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Done: the command is at this path.
    Done(PathBuf),
    /// The person closed the password prompt; nothing was changed.
    Cancelled,
    Failed(String),
}

/// The running binary when it is the executable of a macOS app bundle; `None` elsewhere (other
/// systems, `cargo run`, a symlinked `pled` that is not the bundle itself).
pub fn current_bundle_binary() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    logic::is_bundle_binary(&exe).then_some(exe)
}

/// Where the command stands for `bin`, looking at the known links and every `PATH` entry.
pub fn status(bin: &Path) -> CliStatus {
    scan(
        bin,
        std::env::var_os("PATH").as_deref(),
        std::env::home_dir().as_deref(),
    )
}

fn scan(bin: &Path, path_var: Option<&std::ffi::OsStr>, home: Option<&Path>) -> CliStatus {
    status_from(
        candidate_links(path_var, home)
            .iter()
            .filter_map(|link| classify(link, bin))
            .collect(),
    )
}

/// Links `bin` at the system place. A plain attempt first (no prompt when the directory is
/// writable), the administrator prompt when that is refused or the directory is missing.
pub fn install_system(bin: &Path) -> Outcome {
    let link = PathBuf::from(SYSTEM_LINK);
    match replace_symlink(bin, &link) {
        Ok(()) => return Outcome::Done(link),
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::NotFound
            ) => {}
        Err(err) => return Outcome::Failed(err.to_string()),
    }
    let Some(script) = admin_install_script(bin, &link) else {
        return Outcome::Failed(pled_harness_i18n::t!("settings-cli-err-bad-utf8"));
    };
    match run_admin(&script) {
        Ok(()) => Outcome::Done(link),
        Err(outcome) => outcome,
    }
}

/// Links `bin` at `~/.local/bin/pled`: no administrator, but the person adds the directory to
/// `PATH` themselves ([`USER_PATH_LINE`]); their shell profile is never edited here.
pub fn install_user(bin: &Path) -> Outcome {
    let Some(home) = std::env::home_dir() else {
        return Outcome::Failed(pled_harness_i18n::t!("settings-cli-err-no-home"));
    };
    link_in_home(bin, &home)
}

fn link_in_home(bin: &Path, home: &Path) -> Outcome {
    let link = user_link(home);
    let made = link
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| replace_symlink(bin, &link));
    match made {
        Ok(()) => Outcome::Done(link),
        Err(err) => Outcome::Failed(err.to_string()),
    }
}

/// Deletes the links of an `Installed` status (symlinks that point at this bundle); a refused
/// delete falls back to the administrator prompt. `Err` is `Cancelled` or `Failed`.
pub fn remove(links: &[PathBuf]) -> Result<(), Outcome> {
    for link in links {
        match std::fs::remove_file(link) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
                let script = admin_remove_script(link).ok_or_else(|| {
                    Outcome::Failed(pled_harness_i18n::t!("settings-cli-err-bad-utf8"))
                })?;
                run_admin(&script)?;
            }
            Err(err) => return Err(Outcome::Failed(err.to_string())),
        }
    }
    Ok(())
}

/// `link` made to point at `bin`, replacing a symlink that is already there (never a real file).
fn replace_symlink(bin: &Path, link: &Path) -> io::Result<()> {
    if std::fs::symlink_metadata(link).is_ok_and(|m| m.is_symlink()) {
        std::fs::remove_file(link)?;
    }
    symlink(bin, link)
}

#[cfg(unix)]
fn symlink(bin: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(bin, link)
}

#[cfg(not(unix))]
fn symlink(_bin: &Path, _link: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        pled_harness_i18n::t!("settings-cli-err-links-unsupported"),
    ))
}

/// Runs an AppleScript through `osascript` (the system password prompt); the failures are
/// [`Outcome::Cancelled`] (prompt closed) or [`Outcome::Failed`] with the tool's own message.
/// `cfg!`, not `#[cfg]`: it compiles everywhere and the callers only get here from a macOS bundle.
fn run_admin(script: &str) -> Result<(), Outcome> {
    if !cfg!(target_os = "macos") {
        return Err(Outcome::Failed(pled_harness_i18n::t!(
            "settings-cli-err-macos-only"
        )));
    }
    let out = Command::new("osascript")
        .arg("-e")
        .arg(script)
        .output()
        .map_err(|err| Outcome::Failed(format!("osascript: {err}")))?;
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    Err(if osascript_cancelled(&stderr) {
        Outcome::Cancelled
    } else {
        Outcome::Failed(stderr.trim().to_owned())
    })
}
