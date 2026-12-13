//! What the `bash` tool and the embedded shell it runs commands in on Windows
//! (`pled shell-worker -c`, `pled-harness-shell`) pass each other besides the command:
//!
//! - [`RISK_CEILING_ENV`]: the highest risk the call was cleared for. The shell judges every
//!   command again once its words are expanded and refuses one above it.
//! - [`REPORT_ENV`]: a file the tool created; the shell writes its [`ReportedError`]s there when
//!   it ends, so the tool can add hints without the shell's own output differing from bash's.

use serde::{Deserialize, Serialize};

use crate::state::RiskLevel;

/// Environment variable with the risk ceiling ([`risk_name`]).
pub const RISK_CEILING_ENV: &str = "PLED_SHELL_RISK_CEILING";

/// Environment variable with the path of the report file.
pub const REPORT_ENV: &str = "PLED_SHELL_REPORT";

/// Most errors a report keeps (the first ones).
pub const MAX_REPORT_ERRORS: usize = 16;

/// Most bytes of an error's text a report keeps.
pub const MAX_ERROR_TEXT: usize = 512;

/// `risk` as [`RISK_CEILING_ENV`] spells it.
pub fn risk_name(risk: RiskLevel) -> &'static str {
    match risk {
        RiskLevel::Safe => "safe",
        RiskLevel::Low => "low",
        RiskLevel::Confirm => "confirm",
        RiskLevel::Catastrophic => "catastrophic",
    }
}

/// The risk [`risk_name`] spells `name`.
pub fn parse_risk(name: &str) -> Option<RiskLevel> {
    [
        RiskLevel::Safe,
        RiskLevel::Low,
        RiskLevel::Confirm,
        RiskLevel::Catastrophic,
    ]
    .into_iter()
    .find(|risk| risk_name(*risk) == name)
}

/// What kind of failure a [`ReportedError`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShellErrorKind {
    /// The script did not parse.
    Syntax,
    /// No builtin, function or program has the name.
    CommandNotFound,
    /// The shell's policy refused a command or a redirection after expansion.
    DeniedByPolicy,
    /// A builtin or utility got an option it does not take.
    InvalidOption,
    /// A bash feature the embedded shell does not implement.
    Unsupported,
    /// A command substitution's output went past the shell's limit and was cut.
    OutputCut,
}

/// One failure the shell reported, as bash worded it on stderr, with what the tool
/// needs for a hint.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportedError {
    pub kind: ShellErrorKind,
    /// The command, builtin, utility or file it is about.
    pub subject: String,
    /// The text the shell printed, without the `bash: ` prefix (at most
    /// [`MAX_ERROR_TEXT`] bytes).
    pub text: String,
    /// Names close to a command that was not found.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<String>,
}

/// The report file's content for `errors`.
pub fn render_report(errors: &[ReportedError]) -> String {
    serde_json::to_string(errors).unwrap_or_default()
}

/// The errors in a report file's content; nothing for content that is not one.
pub fn parse_report(content: &str) -> Vec<ReportedError> {
    let mut errors: Vec<ReportedError> = serde_json::from_str(content).unwrap_or_default();
    errors.truncate(MAX_REPORT_ERRORS);
    errors
}

#[cfg(test)]
#[path = "shell_worker_tests.rs"]
mod shell_worker_tests;
