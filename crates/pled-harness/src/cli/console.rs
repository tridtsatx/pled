//! Windows: `pled.exe` is a console program, so Explorer, a Start-menu shortcut or Task
//! Scheduler give it a console of its own. A start that shows no terminal (the desktop GUI,
//! `serve --detach`, `open-url`) lets that console go at once.

#[cfg(any(windows, test))]
use super::{Cli, Command};

/// Whether this start has no use for a console: it opens a window of its own (the GUI) or
/// prints nothing but a pid that nobody reads. `gui_build`: the binary has the desktop GUI;
/// without it a bare `pled` is the terminal UI.
#[cfg(any(windows, test))]
pub(super) fn is_windowless_start(cli: &Cli, gui_build: bool) -> bool {
    match &cli.command {
        Some(Command::Serve { detach, .. }) => *detach,
        Some(Command::OpenUrl { .. }) => gui_build,
        // `pled` and `pled --remote` open the GUI; `pled tui` and every other command talk
        // to the terminal.
        None => gui_build,
        Some(_) => false,
    }
}

/// Frees the console when this process is the only one attached to it (a console
/// somebody else started, such as a `cmd.exe` the user typed in, has other processes and
/// stays). Std handles pointing at the freed console read as invalid; std ignores writes
/// to them.
#[cfg(windows)]
pub(super) fn release_if_alone() {
    use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};

    let mut list = [0u32; 2];
    // SAFETY: `list` holds the 2 entries announced; the call writes at most that many.
    let attached = unsafe { GetConsoleProcessList(list.as_mut_ptr(), list.len() as u32) };
    if attached == 1 {
        // SAFETY: no arguments; detaches this process from its console.
        unsafe { FreeConsole() };
    }
}

#[cfg(test)]
#[path = "console_tests.rs"]
mod console_tests;
