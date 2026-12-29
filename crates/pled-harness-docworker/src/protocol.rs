//! JSON wire protocol between the parent process and `pled-doc-worker`.
//!
//! One request JSON document on stdin (closed at EOF), one response JSON document on stdout.

pub use pled_harness_doc_types::office::{
    OfficeBuildRequest, OfficeBuildResult, OfficeCheckRequest, OfficeCheckResult, OfficeRequest,
    OfficeResult,
};
use pled_harness_doc_types::pdf::{PdfRequest, PdfResponse, WireError};
use serde::{Deserialize, Serialize};

use crate::error::DocError;
use crate::limits::WorkerLimits;

/// Longest Office extension accepted (`docx`, `xlsx`, ...).
const MAX_EXT_CHARS: usize = 8;

/// Test-only fault injection for exercising isolation. Only honored by the worker when
/// `PLED_DOC_TEST_HOOK=1` is present in its environment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TestFault {
    Hang,
    Oom { mib: usize },
    HoldMemory { mib: usize },
    Panic,
    FloodOutput { bytes: usize },
    ProbeEnv { name: String },
}

/// What the worker is asked to run.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DocJob {
    Pdf(PdfRequest),
    Office(OfficeRequest),
    OfficeBuild(OfficeBuildRequest),
    OfficeCheck(OfficeCheckRequest),
}

impl DocJob {
    pub fn path(&self) -> &std::path::Path {
        match self {
            Self::Pdf(req) => &req.path,
            Self::Office(req) => &req.path,
            Self::OfficeBuild(req) => &req.input,
            Self::OfficeCheck(req) => &req.input,
        }
    }

    pub(crate) fn max_input_bytes(&self) -> u64 {
        match self {
            Self::Pdf(req) => req.limits.max_input_bytes,
            Self::Office(req) => req.max_input_bytes,
            Self::OfficeBuild(req) => req.max_input_bytes,
            Self::OfficeCheck(req) => req.max_input_bytes,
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

    pub fn office_build(req: OfficeBuildRequest) -> Self {
        Self::new(DocJob::OfficeBuild(req))
    }

    pub fn office_check(req: OfficeCheckRequest) -> Self {
        Self::new(DocJob::OfficeCheck(req))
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
            DocJob::OfficeBuild(_) | DocJob::OfficeCheck(_) => Ok(()),
        }
    }
}

/// Response written by the worker to stdout.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocResponse {
    Pdf(PdfResponse),
    Office(OfficeResult),
    OfficeBuild(OfficeBuildResult),
    OfficeCheck(OfficeCheckResult),
    PdfFailed(WireError),
    OfficeFailed { message: String },
}
