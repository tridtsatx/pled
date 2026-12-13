//! Running the installed `pled.exe` (`windows-integration install|uninstall`, which owns
//! every change to the user's Windows: PATH, Start-menu shortcut, `pled://` handler,
//! "Installed apps" entry and the uninstall) and reading where it is installed. Off Windows
//! every step is refused: the crate builds there for its logic and tests only.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{installed_dir, launch, run_pled};

#[cfg(not(windows))]
mod other;
#[cfg(not(windows))]
pub use other::{installed_dir, launch, run_pled};

/// What a failed `pled.exe` run said: the end of its stderr, else of its stdout, at most
/// [`FAILURE_MAX_CHARS`] characters (pled prints one line per step, the error last).
pub fn failure_text(stdout: &[u8], stderr: &[u8]) -> String {
    let pick = |bytes: &[u8]| {
        let text = String::from_utf8_lossy(bytes);
        let text = text.trim();
        let skip = text.chars().count().saturating_sub(FAILURE_MAX_CHARS);
        text.chars().skip(skip).collect::<String>()
    };
    let err = pick(stderr);
    if err.is_empty() { pick(stdout) } else { err }
}

/// The window shows the reason in a few lines.
pub const FAILURE_MAX_CHARS: usize = 600;

#[cfg(test)]
#[path = "system_tests.rs"]
mod system_tests;
