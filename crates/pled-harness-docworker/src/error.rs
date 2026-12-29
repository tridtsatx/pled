//! Errors of running a document through the worker.

use std::path::PathBuf;

use pled_harness_doc_types::pdf::PdfError;

#[derive(Debug, thiserror::Error)]
pub enum DocError {
    /// The PDF job itself failed (bad pages, bad ids, unreadable PDF, ...).
    #[error(transparent)]
    Pdf(#[from] PdfError),
    #[error("{0}")]
    Office(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{} is not a regular file", .0.display())]
    NotRegularFile(PathBuf),
    #[error("file is {size} bytes, over the {limit} byte limit")]
    InputTooLarge { size: u64, limit: u64 },
    #[error("worker request is {size} bytes, over the {limit} byte limit")]
    RequestTooLarge { size: usize, limit: usize },
    #[error("document worker timed out after {seconds}s")]
    Timeout { seconds: u64 },
    #[error("document worker used more than {limit} bytes of memory and was stopped")]
    MemoryExceeded { limit: u64 },
    #[error("document worker failed: {0}")]
    WorkerCrashed(String),
    #[error("document worker output exceeded the {limit} byte cap")]
    OutputTooLarge { limit: usize },
    #[error("document worker protocol error: {0}")]
    Protocol(String),
    #[error("too many documents are being read at once; try again shortly")]
    Busy,
}

impl DocError {
    /// Whether this error represents bad caller arguments (maps to `ToolError::InvalidInput`).
    pub fn is_invalid_input(&self) -> bool {
        matches!(self, Self::Pdf(err) if err.is_invalid_input())
    }
}
