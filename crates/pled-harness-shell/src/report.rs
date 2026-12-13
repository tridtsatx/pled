//! Errors as bash words them, never coloured (the reader is a model or a log file), and a
//! record of the ones the `bash` tool can add a hint to: their kind, subject and text
//! (`pled_harness_types::shell_worker`). The record travels beside the output, so what a
//! script sees on stderr stays what bash prints.

use std::sync::{Arc, Mutex};

use brush_core::extensions::{ErrorFormatter, ShellExtensions};
use brush_core::{ErrorKind, Shell};
use pled_harness_types::shell_worker::{
    MAX_ERROR_TEXT, MAX_REPORT_ERRORS, ReportedError, ShellErrorKind,
};

#[cfg(test)]
#[path = "report_tests.rs"]
mod report_tests;

/// The first [`MAX_REPORT_ERRORS`] errors of a run, shared by the shells it starts.
#[derive(Clone, Default)]
pub(crate) struct Report(Arc<Mutex<Vec<ReportedError>>>);

impl Report {
    fn push(&self, error: ReportedError) {
        // A poisoned lock still holds a usable list.
        let mut errors = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if errors.len() < MAX_REPORT_ERRORS {
            errors.push(error);
        }
    }

    /// Records an error of `kind` about `subject`; `text` is cut to [`MAX_ERROR_TEXT`].
    pub(crate) fn record(&self, kind: ShellErrorKind, subject: &str, text: &str) {
        self.push(ReportedError {
            kind,
            subject: subject.to_string(),
            text: cut(text.trim_end(), MAX_ERROR_TEXT).to_string(),
            suggestions: Vec::new(),
        });
    }

    /// The errors recorded so far.
    pub(crate) fn errors(&self) -> Vec<ReportedError> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// `text` up to `max` bytes, on a character boundary.
fn cut(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[derive(Clone, Default)]
pub(crate) struct PlainErrors {
    pub(crate) report: Report,
}

impl ErrorFormatter for PlainErrors {
    fn format_error(
        &self,
        error: &brush_core::Error,
        shell: &Shell<impl ShellExtensions>,
    ) -> String {
        let text = match error.kind() {
            ErrorKind::CommandNotFound(name) => format!("{name}: command not found"),
            _ => error.to_string(),
        };
        if let Some((kind, subject)) = classify(error) {
            let mut reported = ReportedError {
                kind,
                subject: subject.clone(),
                text: cut(&text, MAX_ERROR_TEXT).to_string(),
                suggestions: Vec::new(),
            };
            if kind == ShellErrorKind::CommandNotFound {
                reported.suggestions = crate::suggest::similar_commands(shell, &subject);
            }
            self.report.push(reported);
        }
        // As bash words it, and as the builtins' own errors are: after the shell's (or the
        // script's) name and the line the command is on, `bash: line 2: x: command not found`.
        format!("{}{text}\n", shell.error_prefix())
    }
}

/// The kind and subject of an error the tool has a hint for.
fn classify(error: &brush_core::Error) -> Option<(ShellErrorKind, String)> {
    let kind = match error.kind() {
        ErrorKind::CommandNotFound(name) => (ShellErrorKind::CommandNotFound, name.clone()),
        ErrorKind::DeniedByPolicy(subject, _) => (ShellErrorKind::DeniedByPolicy, subject.clone()),
        ErrorKind::InvalidUsage(usage) => {
            let text = usage.to_string();
            let builtin = text.split(':').next().unwrap_or_default().to_string();
            (ShellErrorKind::InvalidOption, builtin)
        }
        ErrorKind::ParseError(..)
        | ErrorKind::FunctionParseError(..)
        | ErrorKind::WordParseError(..)
        | ErrorKind::TestCommandParseError(..) => (ShellErrorKind::Syntax, "bash".to_string()),
        ErrorKind::Unimplemented(what) | ErrorKind::NotSupportedOnThisPlatform(what) => {
            (ShellErrorKind::Unsupported, (*what).to_string())
        }
        ErrorKind::CommandSubstitutionCut(_) => (
            ShellErrorKind::OutputCut,
            "command substitution".to_string(),
        ),
        // A builtin's own error: what it wraps decides.
        ErrorKind::BuiltinError(inner, _) => {
            let inner: &(dyn std::error::Error + 'static) = inner.as_ref();
            return inner.downcast_ref::<brush_core::Error>().and_then(classify);
        }
        _ => return None,
    };
    Some(kind)
}
