//! `pled windows-integration install|uninstall` (Windows only, hidden): what makes
//! `pled.exe` an installed Windows program. `install.ps1` downloads and verifies the binary,
//! then hands over to this, because the script must also run where PowerShell is locked to
//! ConstrainedLanguage mode (no `Add-Type`, no COM, no .NET calls), while the binary can
//! call the Win32 API directly. The "Installed apps" entry uninstalls through it too.
//!
//! Install: the user PATH, the Start-menu shortcut, the `pled://` handler and the
//! "Installed apps" entry; each extra follows its flag both ways, so a reinstall without
//! one takes it away. Uninstall: stops the daemon, removes the logon task and everything
//! the install wrote, then `pled.exe` itself once this process has exited. User data stays
//! unless `--purge`.

use std::io::{ErrorKind, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::Context;
use clap::Subcommand;
use pled_harness_config::Paths;
use pled_harness_i18n::t;

use super::service_cmd::System;
use super::{service_task, win_registry as registry, win_shell as shell, win_values};

#[path = "win_integration/ownership.rs"]
mod ownership;
use ownership::Profile;
use pled_harness_update::ownership::{Ownership, linked};

#[derive(Subcommand, Debug)]
pub enum WinIntegrationAction {
    /// Register pled.exe with Windows: user PATH, Start-menu shortcut, `pled://` links
    /// and the "Installed apps" entry.
    Install {
        /// Leave the user PATH alone (and take this folder out of it).
        #[arg(long)]
        no_path: bool,
        /// No Start-menu shortcut (an existing one is removed).
        #[arg(long)]
        no_shortcut: bool,
        /// No `pled://` link handler (an existing one is removed).
        #[arg(long)]
        no_url_handler: bool,
        /// Check for conflicting registrations before placing the new executable.
        #[arg(long)]
        check_only: bool,
        /// The folder holding pled.exe; default: this program's.
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
    },
    /// Undo `install`, stop the daemon and delete pled.exe; settings, logins and sessions
    /// stay unless `--purge`.
    Uninstall {
        /// Delete only known Pled Harness settings and data.
        #[arg(long)]
        purge: bool,
    },
}

/// Runs before the config is required: a broken config must not block an uninstall.
pub fn run(action: &WinIntegrationAction) -> anyhow::Result<()> {
    let paths = Paths::discover();
    let config = pled_harness_config::load(&paths).ok();
    let language = config.as_ref().map_or(pled_harness_i18n::AUTO, |config| {
        config.ui.language.as_str()
    });
    pled_harness_app::language::apply(&paths, language);
    let mut out = std::io::stdout();
    match action {
        WinIntegrationAction::Install {
            no_path,
            no_shortcut,
            no_url_handler,
            check_only,
            dir,
        } => {
            let current = this_exe()?;
            let exe = match dir {
                Some(dir) => std::path::absolute(dir.join("pled.exe"))?,
                None => current.clone(),
            };
            if !check_only && !same_path(&exe, &current) {
                // --dir must not register an arbitrary pled.exe as the Harness.
                anyhow::ensure!(
                    std::fs::canonicalize(&exe)? == std::fs::canonicalize(&current)?,
                    t!(
                        "win-integration-registry-failed",
                        key = win_values::UNINSTALL_KEY,
                        error = ErrorKind::InvalidInput.to_string()
                    )
                );
            }
            check_registrations(&exe, !no_shortcut, !no_url_handler)?;
            if *check_only {
                return Ok(());
            }
            install(&exe, !no_path, !no_shortcut, !no_url_handler, &mut out)
        }
        WinIntegrationAction::Uninstall { purge } => {
            let socket = config
                .and_then(|config| config.daemon.socket)
                .unwrap_or_else(|| paths.socket_path());
            uninstall(&this_exe()?, &socket, *purge, &mut out)
        }
    }
}

/// At every start: a self-update swaps the exe but not the "Installed apps" version.
pub fn refresh_install_record() {
    // A staged download and a portable copy must not update another install's entry.
    if !this_exe()
        .and_then(|exe| uninstall_for(&exe))
        .is_ok_and(|record| record == Ownership::Ours)
    {
        return;
    }
    if let Err(err) = registry::refresh_display_version(pled_harness_config::APP_VERSION) {
        log::debug!("installed-apps version not refreshed: {err:#}");
    }
}

fn this_exe() -> anyhow::Result<PathBuf> {
    std::env::current_exe().context(t!("cli-serve-exe-failed"))
}

/// One finished step, as install.ps1 prints its own: `  + <what happened>`.
fn done(out: &mut dyn Write, line: String) -> anyhow::Result<()> {
    writeln!(out, "  + {line}")?;
    Ok(())
}

fn same_path(left: &Path, right: &Path) -> bool {
    left.as_os_str().eq_ignore_ascii_case(right.as_os_str())
}

// Only a missing *root* key is available. An incomplete or unreadable command
// under an existing key is not permission to take it over.
fn registration(root: &str, subkey: &str, name: &str, expected: &str) -> anyhow::Result<Ownership> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    let key = match RegKey::predef(HKEY_CURRENT_USER).open_subkey(root) {
        Ok(key) => key,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Ownership::Missing),
        Err(err) => anyhow::bail!(t!(
            "win-integration-registry-failed",
            key = root,
            error = err.to_string()
        )),
    };
    let value = key
        .open_subkey(subkey)
        .and_then(|cmd| cmd.get_value::<String, _>(name));
    Ok(Ownership::classify(
        Some(&value.unwrap_or_default()),
        expected,
    ))
}

fn links_for(exe: &Path) -> anyhow::Result<Ownership> {
    registration(
        win_values::URL_KEY,
        r"shell\open\command",
        "",
        &win_values::url_command(exe),
    )
}

fn uninstall_for(exe: &Path) -> anyhow::Result<Ownership> {
    registration(
        win_values::UNINSTALL_KEY,
        "",
        "UninstallString",
        &format!("\"{}\" windows-integration uninstall", exe.display()),
    )
}

fn shortcut_for(exe: &Path) -> anyhow::Result<Ownership> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{HSTRING, Interface};

    let lnk = shell::shortcut_path()?;
    match std::fs::symlink_metadata(&lnk) {
        Ok(meta) if linked(&meta) || !meta.is_file() => {
            return Ok(Ownership::Foreign);
        }
        Ok(_) => {}
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Ownership::Missing),
        Err(err) => return Err(err.into()),
    }
    // SAFETY: the interfaces and the path buffer live inside the COM apartment.
    // Read the stored path without resolving or launching the shortcut.
    let target = unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = (|| -> windows::core::Result<PathBuf> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.cast::<IPersistFile>()?
                .Load(&HSTRING::from(lnk.as_path()), STGM_READ)?;
            let mut path = vec![0u16; 32768];
            link.GetPath(&mut path, Default::default(), Default::default())?;
            let len = path.iter().position(|&c| c == 0).unwrap_or(path.len());
            use std::os::windows::ffi::OsStringExt;
            Ok(std::ffi::OsString::from_wide(&path[..len]).into())
        })();
        if init.is_ok() {
            CoUninitialize();
        }
        result
    };
    Ok(if target.is_ok_and(|target| same_path(&target, exe)) {
        Ownership::Ours
    } else {
        Ownership::Foreign
    })
}

fn check_registrations(exe: &Path, shortcut: bool, links: bool) -> anyhow::Result<()> {
    let conflict = std::io::Error::from(ErrorKind::AlreadyExists);
    if shortcut && shortcut_for(exe)? == Ownership::Foreign {
        anyhow::bail!(t!(
            "win-integration-shortcut-failed",
            error = conflict.to_string()
        ));
    }
    if links && links_for(exe)? == Ownership::Foreign {
        anyhow::bail!(t!(
            "win-integration-registry-failed",
            key = win_values::URL_KEY,
            error = conflict.to_string()
        ));
    }
    if uninstall_for(exe)? == Ownership::Foreign {
        anyhow::bail!(t!(
            "win-integration-registry-failed",
            key = win_values::UNINSTALL_KEY,
            error = conflict.to_string()
        ));
    }
    Ok(())
}

fn install(
    exe: &Path,
    path: bool,
    shortcut: bool,
    links: bool,
    out: &mut dyn Write,
) -> anyhow::Result<()> {
    let size = std::fs::metadata(exe)
        .ok()
        .filter(std::fs::Metadata::is_file)
        .map(|meta| meta.len())
        .with_context(|| t!("win-integration-no-exe", path = exe.display().to_string()))?;
    let dir = exe.parent().unwrap_or(exe);
    let shown = dir.display().to_string();
    if path {
        if registry::add_to_path(dir)? {
            shell::announce_environment();
            done(out, t!("win-integration-path-added", dir = &shown))?;
        } else {
            done(out, t!("win-integration-path-present", dir = &shown))?;
        }
    } else if registry::remove_from_path(dir)? {
        shell::announce_environment();
        done(out, t!("win-integration-path-removed", dir = &shown))?;
    }
    if shortcut {
        let lnk = shell::create_shortcut(exe)?;
        let lnk = lnk.display().to_string();
        done(out, t!("win-integration-shortcut", path = lnk))?;
    } else if shortcut_for(exe)? == Ownership::Ours
        && let Some(lnk) = shell::remove_shortcut()?
    {
        let lnk = lnk.display().to_string();
        done(out, t!("win-integration-shortcut-removed", path = lnk))?;
    }
    if links {
        registry::register_links(exe)?;
        done(out, t!("win-integration-links"))?;
    } else if links_for(exe)? == Ownership::Ours && registry::remove_links()? {
        done(out, t!("win-integration-links-removed"))?;
    }
    registry::register_uninstall(
        exe,
        pled_harness_config::APP_VERSION,
        win_values::size_kib(size),
    )?;
    done(out, t!("win-integration-entry"))
}

fn uninstall(exe: &Path, socket: &Path, purge: bool, out: &mut dyn Write) -> anyhow::Result<()> {
    let exe = std::path::absolute(exe).context(t!("cli-serve-exe-failed"))?;
    let dir = exe.parent().unwrap_or(&exe).to_path_buf();
    // The daemon runs from this exe and would keep it.
    let daemon = stop_daemon(socket, out)?;
    if service_task::remove_if_installed(&System)? {
        done(
            out,
            t!("cli-service-task-removed", task = service_task::TASK_NAME),
        )?;
    }
    if shortcut_for(&exe)? == Ownership::Ours
        && let Some(lnk) = shell::remove_shortcut()?
    {
        let lnk = lnk.display().to_string();
        done(out, t!("win-integration-shortcut-removed", path = lnk))?;
    }
    if links_for(&exe)? == Ownership::Ours && registry::remove_links()? {
        done(out, t!("win-integration-links-removed"))?;
    }
    if registry::remove_from_path(&dir)? {
        shell::announce_environment();
        let shown = dir.display().to_string();
        done(out, t!("win-integration-path-removed", dir = shown))?;
    }
    if uninstall_for(&exe)? == Ownership::Ours && registry::remove_uninstall()? {
        done(out, t!("win-integration-entry-removed"))?;
    }
    remove_data(purge, out)?;
    remove_program(&exe, &dir, daemon, out)
}

/// Asks a running daemon to stop; one with running work is stopped anyway, the user asked
/// to uninstall. A daemon that cannot be stopped is reported and left. Returns the pid of the
/// daemon that was running: it holds `pled.exe` until it has exited, so the cleanup waits
/// for it too.
fn stop_daemon(socket: &Path, out: &mut dyn Write) -> anyhow::Result<Option<u32>> {
    use pled_harness_client::StopOutcome;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(t!("cli-runtime-create-failed"))?;
    let version = pled_harness_config::APP_VERSION;
    let Some(status) = rt.block_on(pled_harness_client::daemon_status(socket, version)) else {
        return Ok(None);
    };
    let stopped: Result<_, pled_harness_client::ClientError> = rt.block_on(async {
        match pled_harness_client::stop_daemon(socket, version, false).await? {
            StopOutcome::Stopped => Ok(None),
            StopOutcome::Pending { work } => {
                pled_harness_client::stop_daemon(socket, version, true)
                    .await
                    .map(|_| Some(work))
            }
        }
    });
    let line = match stopped {
        Ok(None) => t!("win-integration-daemon-stopped"),
        Ok(Some(work)) => t!(
            "win-integration-daemon-stopped-busy",
            work = work.to_string()
        ),
        Err(err) => t!(
            "win-integration-daemon-stop-failed",
            error = err.to_string()
        ),
    };
    done(out, line)?;
    Ok(Some(status.pid))
}

/// Never follow PLED_HOME/PLED_CONFIG overrides: they may point anywhere.
fn remove_data(purge: bool, out: &mut dyn Write) -> anyhow::Result<()> {
    for (var, profile) in [
        ("APPDATA", Profile::Roaming),
        ("LOCALAPPDATA", Profile::Local),
    ] {
        let Some(base) = std::env::var_os(var)
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
        else {
            continue;
        };
        let dir = base.join(win_values::DATA_DIR);
        if !dir.is_dir() {
            continue;
        }
        let shown = dir.display().to_string();
        if !purge {
            done(out, t!("win-integration-data-kept", path = shown))?;
        } else if let Err(err) = ownership::purge(&dir, profile) {
            anyhow::bail!(t!(
                "win-integration-remove-failed",
                path = shown,
                error = err.to_string()
            ));
        } else if !dir.exists() {
            done(out, t!("win-integration-data-removed", path = shown))?;
        }
    }
    Ok(())
}

/// Deletes what the install and updates left in `dir`, then `exe` and `dir` itself. A
/// running exe cannot delete itself: a hidden PowerShell waits for this process (and the
/// `daemon` just stopped) to exit and deletes it, and `dir` when nothing else is in it (a user's own files there stay). When
/// that cannot start, Windows deletes them at the next restart (administrators only).
fn remove_program(
    exe: &Path,
    dir: &Path,
    daemon: Option<u32>,
    out: &mut dyn Write,
) -> anyhow::Result<()> {
    // Out of `dir`: a process sitting in it (this one, or the cleanup that inherits its
    // working dir) keeps it from being deleted.
    let _ = std::env::set_current_dir(std::env::temp_dir());
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if win_values::is_leftover_download(&entry.file_name().to_string_lossy()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    // A Windows update's rename-aside copies (pled-harness-update): `pled.exe.old*`;
    // the ones a still-running daemon holds go with the cleanup below.
    pled_harness_update::remove_old(exe);
    let olds = pled_harness_update::old_paths(exe);
    let mut files: Vec<&Path> = vec![exe];
    files.extend(olds.iter().filter(|p| p.exists()).map(PathBuf::as_path));
    let shown = exe.display().to_string();
    let pids: Vec<u32> = std::iter::once(std::process::id()).chain(daemon).collect();
    let script = win_values::cleanup_script(&pids, &files, dir);
    match spawn_cleanup(&script) {
        Ok(()) => done(out, t!("win-integration-program-removed", path = shown)),
        Err(spawn_err) => match shell::delete_at_restart(exe) {
            Ok(()) => {
                let _ = shell::delete_at_restart(dir);
                done(
                    out,
                    t!("win-integration-program-removed-restart", path = shown),
                )
            }
            Err(_) => done(
                out,
                t!(
                    "win-integration-program-remove-by-hand",
                    path = shown,
                    error = spawn_err.to_string()
                ),
            ),
        },
    }
}

/// Starts the cleanup PowerShell without a window, and out of the terminal's job, which may
/// kill its members when the terminal closes (Windows Terminal, OpenSSH); a job that forbids
/// breakaway refuses that, and the cleanup then starts inside it. Not `DETACHED_PROCESS`:
/// powershell.exe without any console exits before running its command.
fn spawn_cleanup(script: &str) -> std::io::Result<()> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    const ERROR_ACCESS_DENIED: i32 = 5;
    let root = std::env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from);
    let powershell = root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let spawn = |flags: u32| {
        Command::new(&powershell)
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(flags)
            .spawn()
            .map(drop)
    };
    match spawn(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB) {
        Err(err) if err.raw_os_error() == Some(ERROR_ACCESS_DENIED) => spawn(CREATE_NO_WINDOW),
        other => other,
    }
}
