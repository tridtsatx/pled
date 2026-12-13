//! The operating system a command line would run on, as data.
//!
//! The rules of this crate are pure logic, so every platform-dependent decision
//! takes a [`Platform`] instead of reading `cfg!(windows)` where it is made.
//! Only the entry points ([`Platform::host`]) look at the host. That keeps the
//! Windows rules testable on Linux.

/// Where a command line runs: the shell vocabulary and path forms differ.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Platform {
    /// POSIX shells, `/` paths.
    #[default]
    Unix,
    /// Windows: a bash-compatible shell (brush) over `cmd.exe`/PowerShell
    /// programs, drive and UNC paths, a case-insensitive file system.
    Windows,
    /// A Linux command line run by `wsl` on a Windows machine: the Unix
    /// rules, with the Windows drives mounted at `/mnt/<letter>`.
    Wsl,
}

impl Platform {
    /// The platform of the running process: the one `cfg!` in the crate.
    pub fn host() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Unix
        }
    }

    /// Windows vocabulary and path forms apply.
    pub fn is_windows(self) -> bool {
        matches!(self, Self::Windows)
    }

    /// The Windows drives are visible as `/mnt/<letter>`.
    pub fn mounts_windows_drives(self) -> bool {
        matches!(self, Self::Wsl)
    }
}
