//! Diagnostics and errors of theme loading: every message carries `file:line:col`.

use std::fmt;
use std::ops::Range;

/// Most diagnostics one file reports; a file with more problems is not worth listing further.
pub const MAX_DIAGNOSTICS: usize = 8;

/// One located message about a theme file (a warning, or one reason a file was rejected).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub file: String,
    /// 1-based; 0 when the message is about the file as a whole.
    pub line: usize,
    pub col: usize,
    pub message: String,
}

impl Diagnostic {
    /// A message about the file as a whole.
    pub fn file_level(file: &str, message: impl Into<String>) -> Self {
        Self {
            file: file.to_owned(),
            line: 0,
            col: 0,
            message: message.into(),
        }
    }

    /// A message located at byte `span` of `source`.
    pub fn at(
        file: &str,
        source: &str,
        span: Option<Range<usize>>,
        message: impl Into<String>,
    ) -> Self {
        let (line, col) = span.map_or((0, 0), |range| line_col(source, range.start));
        Self {
            file: file.to_owned(),
            line,
            col,
            message: message.into(),
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "{}: {}", self.file, self.message)
        } else {
            write!(
                f,
                "{}:{}:{}: {}",
                self.file, self.line, self.col, self.message
            )
        }
    }
}

/// 1-based line and column (in characters) of byte `offset` in `source`.
pub fn line_col(source: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(source.len());
    let head = source.get(..offset).unwrap_or_default();
    let line = head.matches('\n').count() + 1;
    let col = head
        .rsplit_once('\n')
        .map_or(head, |(_, tail)| tail)
        .chars()
        .count()
        + 1;
    (line, col)
}

/// Why a theme could not be loaded; the previously active theme stays in force.
#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    #[error("theme {0:?} was not found")]
    NotFound(String),
    #[error("cannot read theme file {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("cannot write {path}: {source}")]
    Write {
        path: String,
        source: std::io::Error,
    },
    #[error("{}", join(.0))]
    Invalid(Vec<Diagnostic>),
    #[error("themes extend each other in a cycle: {}", .0.join(" -> "))]
    Cycle(Vec<String>),
    #[error("theme {0:?} is not a valid file name (use letters, digits, '-' and '_')")]
    BadName(String),
    #[error("{0}")]
    Import(String),
}

fn join(diagnostics: &[Diagnostic]) -> String {
    diagnostics
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

#[cfg(test)]
#[path = "error_tests.rs"]
mod error_tests;
