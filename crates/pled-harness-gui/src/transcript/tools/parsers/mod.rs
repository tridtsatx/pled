//! Pure command classification and structured output parsers (no `pled_harness_types` dependency).

pub mod cargo_test;
mod detect;
pub mod diagnostics;
pub mod git;
pub mod git_log_diff;
pub mod git_status;
pub mod js_test;
pub mod nextest;
pub mod pytest;
pub mod search;
mod types;

pub use detect::detect_command;
pub use types::*;

use super::ansi::strip_ansi;

/// Strips ANSI escapes and parses `raw_output` using the renderer matched by `command`.
/// Returns `None` for unknown commands or when output cannot be meaningfully structured.
pub fn parse_command_output(command: &str, raw_output: &str) -> Option<CommandOutput> {
    let kind = detect_command(command);
    if kind == CommandKind::Plain {
        return None;
    }

    let clean = strip_ansi(raw_output);
    match kind {
        CommandKind::CargoTest => cargo_test::parse_cargo_test(&clean)
            .map(CommandOutput::Tests)
            .or_else(|| {
                diagnostics::parse_cargo_diagnostics(&clean).map(CommandOutput::Diagnostics)
            }),
        CommandKind::CargoDiagnostics => {
            diagnostics::parse_cargo_diagnostics(&clean).map(CommandOutput::Diagnostics)
        }
        CommandKind::GitStatus => git::parse_git_status(&clean).map(CommandOutput::GitStatus),
        CommandKind::GitLog => git::parse_git_log(&clean).map(CommandOutput::GitLog),
        CommandKind::GitDiff => git::parse_git_diff(&clean).map(CommandOutput::GitDiff),
        CommandKind::Pytest => pytest::parse_pytest(&clean).map(CommandOutput::Tests),
        CommandKind::JsTest => js_test::parse_js_tests(command, &clean).map(CommandOutput::Tests),
        CommandKind::Plain => None,
    }
}

#[cfg(test)]
#[path = "parsers_tests.rs"]
mod parsers_tests;
