//! The Windows side: `pled.exe` runs hidden and its words come back on failure; the
//! "Installed apps" entry tells where an earlier install went.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

use crate::InstallerError;
use crate::plan::UNINSTALL_KEY;

/// `DETACHED_PROCESS`: the child has no console at all (the launched desktop app).
const DETACHED_PROCESS: u32 = 0x0000_0008;

/// Returns stdout. A staged binary checks registrations against the destination
/// directory, not its temporary file name.
pub fn run_pled(
    exe: &Path,
    args: &[&str],
    check_dir: Option<&Path>,
) -> Result<Vec<u8>, InstallerError> {
    let mut command = Command::new(exe);
    command.args(args);
    if let Some(dir) = check_dir {
        command.arg("--check-only").arg("--dir").arg(dir);
    }
    // `pled.exe` is a console program: started from this windowless one it would open a
    // console of its own.
    pled_harness_sys::hide_console_window(&mut command);
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|source| InstallerError::Run {
            path: exe.to_path_buf(),
            source,
        })?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    Err(InstallerError::Integration {
        status: output.status.to_string(),
        output: super::failure_text(&output.stdout, &output.stderr),
    })
}

/// Starts the installed Pled (a bare `pled.exe` opens the desktop app, as the Start-menu
/// shortcut does), detached from the installer and without any console.
pub fn launch(exe: &Path) -> Result<(), InstallerError> {
    Command::new(exe)
        .current_dir(exe.parent().unwrap_or(exe))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS)
        .spawn()
        .map(drop)
        .map_err(|source| InstallerError::Run {
            path: exe.to_path_buf(),
            source,
        })
}

/// The folder the "Installed apps" entry names, when there is one.
pub fn installed_dir() -> Option<PathBuf> {
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(UNINSTALL_KEY)
        .ok()?;
    let dir: String = key.get_value("InstallLocation").ok()?;
    (!dir.is_empty()).then(|| PathBuf::from(dir))
}
