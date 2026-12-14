//! JSON wire protocol between the parent process and the `pled doc-worker` child process.
//!
//! One request JSON document on stdin (closed at EOF), one response JSON document on stdout.

use std::path::PathBuf;

use pled_harness_pdf::{PdfRequest, PdfResponse, WireError};
use serde::{Deserialize, Serialize};

use crate::error::DocError;
use crate::limits::{MAX_OFFICE_MARKDOWN_CHARS, WorkerLimits};

/// Longest Office extension accepted (`docx`, `xlsx`, ...).
const MAX_EXT_CHARS: usize = 8;

/// Test-only fault injection for exercising isolation. Only honored by the worker when
/// `PLED_DOC_TEST_HOOK=1` is present in its environment, which the runner sets only when a
/// test asks for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TestFault {
    /// Sleep until killed by the parent timeout.
    Hang,
    /// Allocate and touch `mib` MiB, then exit: trips the OS memory cap.
    Oom { mib: usize },
    /// Allocate and touch `mib` MiB, then hold it until killed: trips the parent's RSS watch.
    HoldMemory { mib: usize },
    /// Panic immediately inside the worker.
    Panic,
    /// Emit more stdout bytes than `max_output_bytes`.
    FloodOutput { bytes: usize },
    /// Report the value of environment variable `name` on stderr and fail.
    ProbeEnv { name: String },
}

/// One Office document job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfficeRequest {
    pub path: PathBuf,
    /// Extension without the dot, any case (`docx`, `pptx`, `xlsx`, `xls`, `ods`).
    pub ext: String,
    pub max_input_bytes: u64,
    pub max_markdown_chars: usize,
}

impl OfficeRequest {
    pub fn new(path: PathBuf, ext: impl Into<String>) -> Self {
        Self {
            path,
            ext: ext.into(),
            max_input_bytes: pled_harness_office::MAX_FILE_BYTES as u64,
            max_markdown_chars: MAX_OFFICE_MARKDOWN_CHARS,
        }
    }
}

/// What the worker is asked to read.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DocJob {
    Pdf(PdfRequest),
    Office(OfficeRequest),
}

impl DocJob {
    pub fn path(&self) -> &std::path::Path {
        match self {
            Self::Pdf(req) => &req.path,
            Self::Office(req) => &req.path,
        }
    }

    pub(crate) fn max_input_bytes(&self) -> u64 {
        match self {
            Self::Pdf(req) => req.limits.max_input_bytes,
            Self::Office(req) => req.max_input_bytes,
        }
    }
}

/// Request written by the parent to the worker's stdin.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DocRequest {
    pub job: DocJob,
    #[serde(default)]
    pub limits: WorkerLimits,
    #[doc(hidden)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault: Option<TestFault>,
}

impl DocRequest {
    pub fn pdf(req: PdfRequest) -> Self {
        Self::new(DocJob::Pdf(req))
    }

    pub fn office(req: OfficeRequest) -> Self {
        Self::new(DocJob::Office(req))
    }

    fn new(job: DocJob) -> Self {
        Self {
            job,
            limits: WorkerLimits::default(),
            fault: None,
        }
    }

    /// Shape checks that need neither a file nor a child: run before anything is spawned.
    pub fn validate(&self) -> Result<(), DocError> {
        match &self.job {
            DocJob::Pdf(req) => Ok(req.validate()?),
            DocJob::Office(req) => {
                let ext_ok = !req.ext.is_empty()
                    && req.ext.chars().count() <= MAX_EXT_CHARS
                    && req.ext.chars().all(|c| c.is_ascii_alphanumeric());
                if ext_ok {
                    Ok(())
                } else {
                    Err(DocError::Office(format!(
                        "unsupported office extension {:?}",
                        req.ext.chars().take(MAX_EXT_CHARS + 1).collect::<String>()
                    )))
                }
            }
        }
    }
}

/// Markdown of one Office document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfficeResult {
    pub markdown: String,
    /// The text was cut at `max_markdown_chars`.
    pub truncated: bool,
}

/// Response written by the worker to stdout.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocResponse {
    Pdf(PdfResponse),
    Office(OfficeResult),
    PdfFailed(WireError),
    OfficeFailed { message: String },
}
