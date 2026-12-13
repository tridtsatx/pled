//! Console handling for CLI prompts, pairing codes and desktop starts.
//!
//! Windows: `pled.exe` is a console program, so Explorer, a Start-menu shortcut or Task
//! Scheduler give it a console of its own. A start that shows no terminal (the desktop GUI,
//! `serve --detach`, `open-url`) lets that console go at once.

#[cfg(any(windows, test))]
use super::{Cli, Command};

use std::io::{self, BufRead, IsTerminal};

/// Never draw a QR code to a pipe or guess a width that could wrap it.
pub(super) fn columns() -> Option<usize> {
    let stdout = io::stdout();
    if !stdout.is_terminal() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        let mut size = std::mem::MaybeUninit::<libc::winsize>::uninit();
        // SAFETY: on success TIOCGWINSZ fills the supplied winsize.
        unsafe {
            (libc::ioctl(stdout.as_raw_fd(), libc::TIOCGWINSZ, size.as_mut_ptr()) == 0)
                .then(|| usize::from(size.assume_init().ws_col))
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::Console::{
            CONSOLE_SCREEN_BUFFER_INFO, GetConsoleScreenBufferInfo,
        };
        let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
        // SAFETY: stdout owns the handle and info is writable.
        if unsafe { GetConsoleScreenBufferInfo(stdout.as_raw_handle(), &mut info) } == 0 {
            return None;
        }
        let rect = info.srWindow;
        usize::try_from(i32::from(rect.Right) - i32::from(rect.Left) + 1).ok()
    }
}

/// Disable echo before prompting. Read cancellation keys as input so Drop restores
/// the console even on Ctrl+C.
pub(super) struct SecretInput {
    #[cfg(unix)]
    saved: libc::termios,
    #[cfg(windows)]
    saved: u32,
}

impl SecretInput {
    #[cfg(unix)]
    pub(super) fn start() -> io::Result<Self> {
        let mut saved = std::mem::MaybeUninit::uninit();
        // SAFETY: tcgetattr initializes the termios on success; tcsetattr copies it.
        unsafe {
            if libc::tcgetattr(libc::STDIN_FILENO, saved.as_mut_ptr()) != 0 {
                return Err(io::Error::last_os_error());
            }
            let saved = saved.assume_init();
            let mut mode = saved;
            mode.c_lflag &= !(libc::ECHO | libc::ECHONL | libc::ICANON | libc::ISIG | libc::IEXTEN);
            mode.c_cc[libc::VMIN] = 1;
            mode.c_cc[libc::VTIME] = 0;
            if libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &mode) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self { saved })
        }
    }

    #[cfg(windows)]
    pub(super) fn start() -> io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::Console::{
            ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT, GetConsoleMode,
            SetConsoleMode,
        };
        let handle = io::stdin().as_raw_handle();
        let mut saved = 0;
        // SAFETY: stdin owns the handle; saved is a writable console mode.
        unsafe {
            if GetConsoleMode(handle, &mut saved) == 0
                || SetConsoleMode(
                    handle,
                    saved & !(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT),
                ) == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(Self { saved })
    }
}

impl Drop for SecretInput {
    fn drop(&mut self) {
        #[cfg(unix)]
        // SAFETY: restore the settings obtained for this descriptor at start.
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.saved);
        }
        #[cfg(windows)]
        // SAFETY: restore the mode saved from the same standard handle.
        unsafe {
            use std::os::windows::io::AsRawHandle;
            windows_sys::Win32::System::Console::SetConsoleMode(
                io::stdin().as_raw_handle(),
                self.saved,
            );
        }
    }
}

pub(super) fn secret_line(input: impl BufRead) -> io::Result<Option<String>> {
    let mut bytes = Vec::new();
    for byte in input.bytes() {
        match byte? {
            b'\r' | b'\n' => {
                return String::from_utf8(bytes)
                    .map(Some)
                    .map_err(|_| io::ErrorKind::InvalidData.into());
            }
            3 | 4 | 27 => return Ok(None),
            8 | 127 => {
                // Erase one UTF-8 scalar, including all its continuation bytes.
                while bytes.pop().is_some_and(|b| b & 0xc0 == 0x80) {}
            }
            b if !b.is_ascii_control() => bytes.push(b),
            _ => {}
        }
    }
    Ok(None)
}

/// Whether this start has no use for a console: it opens a window of its own (the GUI) or
/// prints nothing but a pid that nobody reads. `gui_build`: the binary has the desktop GUI;
/// without it a bare `pled` must print the headless commands.
#[cfg(any(windows, test))]
pub(super) fn is_windowless_start(cli: &Cli, gui_build: bool) -> bool {
    match &cli.command {
        Some(Command::Serve { detach, .. }) => *detach,
        Some(Command::OpenUrl { .. }) | None => gui_build,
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
