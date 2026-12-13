//! Windows command vocabulary: the shells that hand a command over (`cmd /c`,
//! `powershell -Command`, `-EncodedCommand`, `wsl`), the lexers of `cmd` and
//! PowerShell lines, and the commands that destroy data there (`del`, `rd`,
//! `Remove-Item`, `format`, `reg delete`, ...).
//!
//! The rules are plain text work: they run on any host (the tests are on
//! Linux) and the caller decides when they apply ([`crate::Platform`]).
//! `cmd` and PowerShell lines are not bash: a backslash is a path separator,
//! `/s` is a switch, `%VAR%` and `$env:VAR` are variables. They are lexed by
//! [`lexer`] in their own grammar, then judged like every other command.

mod args;
pub(crate) mod host;
pub(crate) mod lexer;
pub(crate) mod rules;

use crate::Platform;

/// How a command line is written: which grammar reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Dialect {
    /// bash (brush on Windows, the real shell elsewhere, a WSL shell).
    #[default]
    Posix,
    /// `cmd.exe`.
    Cmd,
    /// `powershell.exe` / `pwsh`.
    PowerShell,
}

/// A command line another shell runs, with where and how it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Payload {
    pub(crate) dialect: Dialect,
    pub(crate) platform: Platform,
    pub(crate) source: String,
}

impl Payload {
    /// A line of `cmd` or PowerShell.
    pub(crate) fn windows(dialect: Dialect, source: String) -> Self {
        Self {
            dialect,
            platform: Platform::Windows,
            source,
        }
    }

    /// A Linux line run by `wsl`.
    pub(crate) fn wsl(source: String) -> Self {
        Self {
            dialect: Dialect::Posix,
            platform: Platform::Wsl,
            source,
        }
    }
}

/// Programs that run the commands they read from standard input when they
/// get no command line.
pub(crate) fn reads_stdin(name: &str) -> bool {
    matches!(
        name,
        "cmd" | "powershell" | "pwsh" | "iex" | "invoke-expression"
    )
}

#[cfg(test)]
#[path = "windows_tests.rs"]
mod windows_tests;
