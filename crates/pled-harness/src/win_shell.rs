//! Shell calls of `pled windows-integration`: the Start-menu shortcut, telling running
//! programs that the user environment changed, and deleting a file at the next restart.

use std::path::{Path, PathBuf};

use anyhow::anyhow;
use pled_harness_i18n::t;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IPersistFile,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SW_SHOWMINNOACTIVE, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use windows::core::{HSTRING, Interface, PCWSTR};

use super::win_values::SHORTCUT;

/// How long one hung top-level window may hold up the broadcast.
const BROADCAST_TIMEOUT_MS: u32 = 5000;

fn shortcut_failed(err: impl std::fmt::Display) -> anyhow::Error {
    anyhow!(t!(
        "win-integration-shortcut-failed",
        error = err.to_string()
    ))
}

/// `<the user's Start-menu Programs folder>\Pled Harness.lnk`.
pub fn shortcut_path() -> anyhow::Result<PathBuf> {
    // SAFETY: a known folder id and no token; the returned buffer is read once, then freed.
    let programs = unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None)
            .map_err(shortcut_failed)?;
        let text = raw.to_hstring();
        CoTaskMemFree(Some(raw.0 as *const _));
        text
    };
    Ok(PathBuf::from(programs.to_os_string()).join(SHORTCUT))
}

/// Writes the shortcut to `exe` (a bare `pled`: the desktop app) and returns its path.
/// `pled.exe` is a console program that drops its console when it opens the window; the
/// shortcut starts it minimized and inactive so that console never flashes up.
pub fn create_shortcut(exe: &Path) -> anyhow::Result<PathBuf> {
    let lnk = shortcut_path()?;
    let dir = exe.parent().unwrap_or(exe);
    let description = HSTRING::from(t!("win-integration-shortcut-description"));
    // SAFETY: COM is set up for this thread and torn down after; every interface is a
    // `windows` smart pointer released on drop, inside the closure, before `CoUninitialize`.
    let saved = unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let saved = (|| -> windows::core::Result<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(exe))?;
            link.SetWorkingDirectory(&HSTRING::from(dir))?;
            link.SetIconLocation(&HSTRING::from(exe), 0)?;
            link.SetDescription(&description)?;
            link.SetShowCmd(SW_SHOWMINNOACTIVE)?;
            link.cast::<IPersistFile>()?
                .Save(&HSTRING::from(lnk.as_path()), true)
        })();
        if init.is_ok() {
            CoUninitialize();
        }
        saved
    };
    saved.map_err(shortcut_failed)?;
    Ok(lnk)
}

/// Removes the shortcut; `None` when there was none.
pub fn remove_shortcut() -> anyhow::Result<Option<PathBuf>> {
    let lnk = shortcut_path()?;
    match std::fs::remove_file(&lnk) {
        Ok(()) => Ok(Some(lnk)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(anyhow!(t!(
            "win-integration-remove-failed",
            path = lnk.display().to_string(),
            error = err.to_string()
        ))),
    }
}

/// `WM_SETTINGCHANGE` "Environment" to every top-level window: Explorer re-reads the user
/// PATH, so terminals started afterwards see the change. Best effort: a window that does not
/// answer changes nothing for the others.
pub fn announce_environment() {
    let name = HSTRING::from("Environment");
    // SAFETY: `name` is NUL-terminated and outlives the call; the timeout bounds it.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(name.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            BROADCAST_TIMEOUT_MS,
            None,
        );
    }
}

/// Asks Windows to delete `path` (a file, or an empty directory) at the next restart.
/// Windows only allows it to administrators.
pub fn delete_at_restart(path: &Path) -> windows::core::Result<()> {
    // SAFETY: a NUL-terminated path that outlives the call; no new name means delete.
    unsafe {
        MoveFileExW(
            &HSTRING::from(path),
            PCWSTR::null(),
            MOVEFILE_DELAY_UNTIL_REBOOT,
        )
    }
}
