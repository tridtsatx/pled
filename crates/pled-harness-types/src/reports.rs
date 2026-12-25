//! Wire DTOs for anonymous bug reports and feedback (`Request::PreviewBugReport`,
//! `Request::SubmitBugReport`, `Request::SubmitFeedback`). Pure types only — no IO or tokio.

use serde::{Deserialize, Serialize};

pub const REPORT_TITLE_MAX_CHARS: usize = 160;
pub const REPORT_BODY_MAX_CHARS: usize = 4_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportSource {
    #[default]
    SlashCommand,
    Cli,
    Agent,
}

impl ReportSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SlashCommand => "slash_command",
            Self::Cli => "cli",
            Self::Agent => "agent",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BugCategory {
    #[default]
    General,
    Crash,
    Ui,
    Tools,
    Provider,
    Remote,
    Performance,
    Other,
}

impl BugCategory {
    pub const ALL: [Self; 8] = [
        Self::General,
        Self::Ui,
        Self::Tools,
        Self::Provider,
        Self::Remote,
        Self::Crash,
        Self::Performance,
        Self::Other,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Crash => "crash",
            Self::Ui => "ui",
            Self::Tools => "tools",
            Self::Provider => "provider",
            Self::Remote => "remote",
            Self::Performance => "performance",
            Self::Other => "other",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "general" => Some(Self::General),
            "crash" => Some(Self::Crash),
            "ui" => Some(Self::Ui),
            "tools" => Some(Self::Tools),
            "provider" => Some(Self::Provider),
            "remote" => Some(Self::Remote),
            "performance" => Some(Self::Performance),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackCategory {
    Feature,
    #[default]
    Improvement,
    Ux,
    Performance,
    Other,
}

impl FeedbackCategory {
    pub const ALL: [Self; 5] = [
        Self::Feature,
        Self::Improvement,
        Self::Ux,
        Self::Performance,
        Self::Other,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Feature => "feature",
            Self::Improvement => "improvement",
            Self::Ux => "ux",
            Self::Performance => "performance",
            Self::Other => "other",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "feature" => Some(Self::Feature),
            "improvement" => Some(Self::Improvement),
            "ux" => Some(Self::Ux),
            "performance" => Some(Self::Performance),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyCheckSummary {
    pub checked_bytes: u32,
    pub scrubbed_log_lines: u32,
    pub dropped_log_lines: u32,
    pub diagnostics_included: bool,
    pub passed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub violation: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BugReportPreview {
    pub payload_json: String,
    pub privacy: PrivacyCheckSummary,
}
