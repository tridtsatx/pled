//! The `bash` tool's side of the embedded shell (Windows, `pled shell-worker`;
//! `pled_harness_types::shell_worker`): the risk ceiling a call passes it, and the hints
//! drawn from the errors it reports.

use pled_harness_types::shell_worker::{ReportedError, ShellErrorKind};
use pled_harness_types::{Mode, RiskLevel};

#[cfg(test)]
#[path = "bash_shell_tests.rs"]
mod bash_shell_tests;

/// The highest risk the shell lets a command reach once its words are expanded: what the
/// call was cleared at (by the matrix, a rule or the user), and never below what the mode
/// runs without asking.
pub(crate) fn risk_ceiling(mode: Mode, cleared: RiskLevel) -> RiskLevel {
    let unasked = match mode {
        Mode::Build | Mode::Plan => RiskLevel::Safe,
        Mode::Auto => RiskLevel::Low,
        Mode::Bypass => RiskLevel::Confirm,
    };
    cleared.max(unasked)
}

/// One hint per kind of error, in the order they first came; `None` when there is none.
pub(crate) fn hints(errors: &[ReportedError]) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut seen: Vec<ShellErrorKind> = Vec::new();
    for error in errors {
        if seen.contains(&error.kind) {
            continue;
        }
        seen.push(error.kind);
        lines.push(hint(error));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn hint(error: &ReportedError) -> String {
    let subject = &error.subject;
    match error.kind {
        ShellErrorKind::DeniedByPolicy => format!(
            "Hint: the shell refused `{subject}` after expanding it: it rates above what this \
             call was cleared for, and none of it ran. Name the target literally in the \
             command (no variable or substitution) so it is reviewed before it runs, or ask \
             the user."
        ),
        ShellErrorKind::CommandNotFound if error.suggestions.is_empty() => format!(
            "Hint: `{subject}` is not a builtin of the embedded shell, a function, or a \
             program on PATH."
        ),
        ShellErrorKind::CommandNotFound => {
            let names: Vec<String> = error.suggestions.iter().map(|n| format!("`{n}`")).collect();
            format!(
                "Hint: `{subject}` was not found; did you mean {}?",
                names.join(", ")
            )
        }
        ShellErrorKind::InvalidOption => format!(
            "Hint: `{subject}` here is the embedded shell's own, with a subset of the GNU/bash \
             options; use the options its usage line lists, or another tool for the rest."
        ),
        ShellErrorKind::Unsupported => format!(
            "Hint: `{subject}` is not implemented by the embedded shell (rush-p); write it \
             another way."
        ),
        ShellErrorKind::Syntax => "Hint: the embedded shell (rush-p, bash-compatible) could \
             not parse the command; if it is valid bash, write that part more plainly \
             (separate lines, fewer nested quotes)."
            .to_string(),
        ShellErrorKind::OutputCut => "Hint: a command substitution `$(...)` produced more \
             output than the shell keeps and was cut; write the output to a file instead."
            .to_string(),
    }
}
