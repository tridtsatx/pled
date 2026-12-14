//! Error types for PDF parsing, rendering, and worker isolation.

use serde::{Deserialize, Serialize};

/// Lossless wire representation of errors returned by the `pled pdf-worker` child process.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WireError {
    InputTooLarge { size: u64, limit: u64 },
    InvalidPdf { message: String },
    InvalidPageSpec { message: String },
    InvalidImageId { id: String },
    TooManyImages { requested: usize, limit: usize },
    ImageNotFound { id: String, hint: String },
    Extract { message: String },
    Render { message: String },
    Io { message: String },
}

#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    #[error("pdf io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("pdf file is {size} bytes, over the {limit} byte limit")]
    InputTooLarge { size: u64, limit: u64 },
    #[error("invalid pdf: {0}")]
    InvalidPdf(String),
    #[error("invalid page specification: {0}")]
    InvalidPageSpec(String),
    #[error("invalid image id {0:?}: expected format like \"p3#2\"")]
    InvalidImageId(String),
    #[error("requested {requested} images, over the per-call limit of {limit}")]
    TooManyImages { requested: usize, limit: usize },
    #[error("image {id} not found{hint}")]
    ImageNotFound { id: String, hint: String },
    #[error("pdf worker timed out after {seconds}s")]
    Timeout { seconds: u64 },
    #[error("pdf worker failed: {0}")]
    WorkerCrashed(String),
    #[error("pdf worker output exceeded the {limit} byte cap")]
    OutputTooLarge { limit: usize },
    #[error("pdf worker protocol error: {0}")]
    Protocol(String),
    #[error("pdf extraction failed: {0}")]
    Extract(String),
    #[error("pdf rendering failed: {0}")]
    Render(String),
}

impl PdfError {
    /// Whether this error represents bad caller arguments (maps to `ToolError::InvalidInput`).
    pub fn is_invalid_input(&self) -> bool {
        matches!(
            self,
            Self::InvalidPageSpec(_)
                | Self::InvalidImageId(_)
                | Self::TooManyImages { .. }
                | Self::ImageNotFound { .. }
        )
    }

    pub(crate) fn to_wire(&self) -> WireError {
        match self {
            Self::InputTooLarge { size, limit } => WireError::InputTooLarge {
                size: *size,
                limit: *limit,
            },
            Self::InvalidPdf(message) => WireError::InvalidPdf {
                message: message.clone(),
            },
            Self::InvalidPageSpec(message) => WireError::InvalidPageSpec {
                message: message.clone(),
            },
            Self::InvalidImageId(id) => WireError::InvalidImageId { id: id.clone() },
            Self::TooManyImages { requested, limit } => WireError::TooManyImages {
                requested: *requested,
                limit: *limit,
            },
            Self::ImageNotFound { id, hint } => WireError::ImageNotFound {
                id: id.clone(),
                hint: hint.clone(),
            },
            Self::Extract(message) => WireError::Extract {
                message: message.clone(),
            },
            Self::Render(message) => WireError::Render {
                message: message.clone(),
            },
            Self::Io(err) => WireError::Io {
                message: err.to_string(),
            },
            Self::Timeout { .. }
            | Self::WorkerCrashed(_)
            | Self::OutputTooLarge { .. }
            | Self::Protocol(_) => WireError::Io {
                message: self.to_string(),
            },
        }
    }

    pub(crate) fn from_wire(wire: WireError) -> Self {
        match wire {
            WireError::InputTooLarge { size, limit } => Self::InputTooLarge { size, limit },
            WireError::InvalidPdf { message } => Self::InvalidPdf(message),
            WireError::InvalidPageSpec { message } => Self::InvalidPageSpec(message),
            WireError::InvalidImageId { id } => Self::InvalidImageId(id),
            WireError::TooManyImages { requested, limit } => {
                Self::TooManyImages { requested, limit }
            }
            WireError::ImageNotFound { id, hint } => Self::ImageNotFound { id, hint },
            WireError::Extract { message } => Self::Extract(message),
            WireError::Render { message } => Self::Render(message),
            WireError::Io { message } => Self::WorkerCrashed(message),
        }
    }
}
