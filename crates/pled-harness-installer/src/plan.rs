//! What an install does: where from, where to, and which extras. The same names and
//! defaults as `install.ps1`, so the two installers leave the same system behind: both put
//! `pled.exe` in place and hand the Windows side to `pled.exe windows-integration`.

use std::path::{Path, PathBuf};

use crate::InstallerError;

/// The release server, as `install.ps1` (`PLED_INSTALL_BASE` overrides it).
pub const DEFAULT_BASE: &str = "https://pled.sh";
/// The installed program.
pub const EXE: &str = "pled.exe";
/// The product name the window shows.
pub const PRODUCT: &str = "Pled Harness";
/// The "Installed apps" entry `pled.exe windows-integration` writes; its `InstallLocation`
/// tells a reinstall or an uninstall where Pled is.
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\PledHarness";
/// The argument that turns the installer into the uninstaller.
pub const UNINSTALL_ARG: &str = "--uninstall";
/// No window: install (or with [`UNINSTALL_ARG`] uninstall) with the defaults, for package
/// managers and scripts. The exit code tells the outcome.
pub const SILENT_ARG: &str = "--silent";

/// What the program does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Install,
    Uninstall,
}

/// The command line (program name excluded).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Args {
    pub mode: Mode,
    /// Run without a window.
    pub silent: bool,
    /// Print the usage and exit.
    pub help: bool,
}

/// Reads the command line. Unknown arguments are ignored: a double click passes none, and a
/// package manager may add its own.
pub fn parse_args<S: AsRef<str>>(args: &[S]) -> Args {
    let has = |flags: &[&str]| args.iter().any(|arg| flags.contains(&arg.as_ref()));
    Args {
        mode: if has(&[UNINSTALL_ARG]) {
            Mode::Uninstall
        } else {
            Mode::Install
        },
        silent: has(&[SILENT_ARG]),
        help: has(&["--help", "-h", "/?"]),
    }
}

/// One install: the choices of the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The release server, without a trailing slash.
    pub base: String,
    pub dir: PathBuf,
    pub shortcut: bool,
    pub path: bool,
    pub links: bool,
}

impl Plan {
    pub fn exe(&self) -> PathBuf {
        self.dir.join(EXE)
    }

    /// The arguments of the installed `pled.exe` that register it with Windows; each extra
    /// left out is also taken away, so a reinstall with a box cleared removes that extra.
    pub fn integration_args(&self) -> Vec<&'static str> {
        let mut args = vec!["windows-integration", "install"];
        for (wanted, flag) in [
            (self.path, "--no-path"),
            (self.shortcut, "--no-shortcut"),
            (self.links, "--no-url-handler"),
        ] {
            if !wanted {
                args.push(flag);
            }
        }
        args
    }
}

/// The arguments of the installed `pled.exe` that uninstall it: it stops its daemon, removes
/// what the install registered and then itself; `purge` also deletes the user's data.
pub fn uninstall_args(purge: bool) -> Vec<&'static str> {
    let mut args = vec!["windows-integration", "uninstall"];
    if purge {
        args.push("--purge");
    }
    args
}

/// The release server: `PLED_INSTALL_BASE`, else pled.sh. Only http(s): the sha256 comes from
/// the same server, so another scheme proves nothing.
pub fn base_from(env: Option<&str>) -> Result<String, InstallerError> {
    let base = env
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_BASE)
        .trim_end_matches('/');
    if base.starts_with("https://") || base.starts_with("http://") {
        Ok(base.to_string())
    } else {
        Err(InstallerError::BadBase(base.to_string()))
    }
}

/// Where to install or what to uninstall: `PLED_INSTALL_DIR` (as in `install.ps1`, so a test
/// never touches the real install), else where the "Installed apps" entry says Pled is, else
/// `<local app data>\Programs\Pled`.
pub fn target_dir(
    env: Option<&Path>,
    installed: Option<PathBuf>,
    local_data: Option<&Path>,
) -> Option<PathBuf> {
    env.filter(|dir| !dir.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or(installed)
        .or_else(|| local_data.map(|local| local.join("Programs").join("Pled")))
}

/// Pled's own data: config under the roaming app data, data, state and cache under the local
/// one (`pled-harness-config` paths.rs). Kept by an uninstall unless the user asks otherwise.
pub fn data_dirs(roaming: Option<&Path>, local: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = [roaming, local]
        .into_iter()
        .flatten()
        .map(|root| root.join("Pled"))
        .collect();
    dirs.dedup();
    dirs
}

/// [`data_dirs`] of this user that exist.
pub fn data_dirs_here() -> Vec<PathBuf> {
    data_dirs(
        dirs::config_dir().as_deref(),
        dirs::data_local_dir().as_deref(),
    )
    .into_iter()
    .filter(|dir| dir.exists())
    .collect()
}

/// Bytes as the window shows them: `12.3 MiB`.
pub fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod plan_tests;
