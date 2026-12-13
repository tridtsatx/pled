//! Command lines of another shell and the Windows vocabulary: `cmd /c`,
//! `powershell -Command`, `wsl` payloads are walked in their own grammar and on
//! their own platform; `del`, `rd`, `Remove-Item`, `format`, `reg`, ... are
//! rated by [`crate::windows::rules`].

use super::{Assessor, MAX_DEPTH, Via, confirm};
use crate::paths;
use crate::tokenize::Token;
use crate::windows::rules::{self, Action};
use crate::windows::{Dialect, Payload, lexer, reads_stdin};
use crate::{RiskFinding, RiskLevel};

/// Markers of PowerShell code that deletes or writes files, or builds code,
/// through .NET: no command on the line names them.
const DOTNET_MARKERS: &[&str] = &[
    ".delete(",
    "::delete(",
    "[io.file]",
    "[io.directory]",
    "[system.io.file]",
    "[system.io.directory]",
    "[scriptblock]::create",
    "add-type",
];

impl Assessor<'_> {
    /// Walk a command line a program handed to another shell, there.
    pub(super) fn payload(&mut self, payload: &Payload, via: Via<'_>, depth: usize) {
        if depth > MAX_DEPTH {
            self.unreadable(confirm(
                "inline shells are nested too deeply to check".into(),
            ));
            return;
        }
        let saved = (self.platform, self.dialect);
        (self.platform, self.dialect) = (payload.platform, payload.dialect);
        match payload.dialect {
            Dialect::Posix => self.script_via(&payload.source, via, false, depth),
            dialect => self.foreign_script(dialect, &payload.source, via, depth),
        }
        (self.platform, self.dialect) = saved;
    }

    /// A `cmd` or PowerShell line: lexed in its grammar, each command judged
    /// like any other.
    fn foreign_script(&mut self, dialect: Dialect, source: &str, via: Via<'_>, depth: usize) {
        let parsed = lexer::parse(dialect, source);
        let mut unresolved = parsed.unresolved;
        unresolved.dedup();
        for reason in unresolved {
            self.unreadable(confirm(format!(
                "the command line contains {reason}, which cannot be checked statically"
            )));
        }
        if dialect == Dialect::PowerShell {
            // `iex (…)`: the parenthesised argument is a command of its own
            // above, and what it yields is run.
            let evaluates_expression = parsed.commands.iter().any(|command| {
                matches!(
                    command.words.as_slice(),
                    [word] if matches!(
                        word.text.to_ascii_lowercase().as_str(),
                        "iex" | "invoke-expression"
                    )
                ) && !command.receives_pipe
            });
            if evaluates_expression {
                self.unreadable(confirm(
                    "`Invoke-Expression` runs a string computed at run time, which cannot be \
                     checked before it runs"
                        .into(),
                ));
            }
            let lower = source.to_ascii_lowercase();
            if DOTNET_MARKERS.iter().any(|marker| lower.contains(marker)) {
                self.unreadable(confirm(
                    "PowerShell code calls .NET to delete or write files or to build code, which \
                     cannot be checked statically"
                        .into(),
                ));
            }
        }
        for command in &parsed.commands {
            self.command(command, via, false, depth);
        }
    }

    /// `name` (a program of the Windows vocabulary) read from the pipe.
    pub(super) fn reads_commands_from_pipe(&self, name: &str) -> bool {
        self.platform.is_windows() && reads_stdin(name)
    }

    /// Rate a command of the Windows vocabulary; `false` when `name` is not
    /// one, which leaves it to the Unix rules.
    pub(super) fn windows_command(
        &mut self,
        name: &str,
        words: &[Token],
        receives_pipe: bool,
        via: Via<'_>,
    ) -> bool {
        if !self.platform.is_windows() {
            return false;
        }
        let Some(actions) = rules::plan(self.dialect, name, words) else {
            return false;
        };
        for action in actions {
            match action {
                Action::Fixed {
                    level,
                    reason,
                    target,
                } => self.findings.push(RiskFinding {
                    level,
                    reason,
                    target,
                }),
                Action::Remove { targets, recursive } => {
                    let targets: Vec<&str> = targets.iter().map(String::as_str).collect();
                    self.removal(name, &targets, recursive, receives_pipe, via);
                }
                Action::Write(paths) => {
                    for path in &paths {
                        self.protected_write(path);
                    }
                }
                Action::Permissions { targets, recursive } => {
                    for target in &targets {
                        if let Some(finding) = paths::classify_target_on(
                            self.platform,
                            target,
                            recursive,
                            self.cwd,
                            self.home,
                            false,
                        ) && (recursive || finding.level == RiskLevel::Catastrophic)
                        {
                            self.findings.push(finding);
                        }
                    }
                }
            }
        }
        true
    }
}
