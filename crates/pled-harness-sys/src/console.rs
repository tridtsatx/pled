//! Keeping console windows away from child processes.
//!
//! The daemon has no console (`DETACHED_PROCESS`), and so has the desktop GUI: a console
//! program such as `cmd.exe`, `git.exe` or `schtasks.exe` started from either one gets a
//! console window of its own unless `CREATE_NO_WINDOW` is passed. These helpers set it; off
//! Windows they do nothing.

/// `CREATE_NO_WINDOW`: the child runs on a console that has no window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Starts `cmd` without a console window. Replaces any other creation flags set on `cmd`:
/// call it where the command is built, and add further flags afterwards.
pub fn hide_console_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// [`hide_console_window`] for a tokio command.
pub fn hide_console_window_tokio(
    cmd: &mut tokio::process::Command,
) -> &mut tokio::process::Command {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}
