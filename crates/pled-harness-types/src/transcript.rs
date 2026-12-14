//! Client-facing transcript items. The daemon converts model history into these;
//! clients never see provider message formats.

use serde::{Deserialize, Serialize};

use crate::ids::{AgentId, CallId, TaskId};
use crate::state::{PermissionRequest, ToastLevel};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    Running,
    Ok,
    Error,
    /// Command moved to the background; `task` on the item points at it.
    Backgrounded,
    Denied,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffStat {
    pub added: u32,
    pub removed: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TranscriptKind {
    User {
        text: String,
    },
    Assistant {
        text: String,
        complete: bool,
    },
    Reasoning {
        text: String,
        complete: bool,
    },
    ToolCall {
        call_id: CallId,
        name: String,
        /// `Bash cargo build --release`, `Edit src/sidebar.rs`.
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        intent: Option<String>,
        status: ToolStatus,
        /// Output tail for the transcript row (bounded by the daemon).
        preview: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        diff: Option<DiffStat>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task: Option<TaskId>,
    },
    Notice {
        level: ToastLevel,
        text: String,
    },
    Permission(PermissionRequest),
    /// A question the model asked, with the answer once it has one.
    Question {
        question: crate::question::Question,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer: Option<crate::question::QuestionAnswer>,
    },
    /// Images shown right below the preceding item: the user message or the tool
    /// call that carried them. Bytes are not on the wire; clients load them from the
    /// image store by hash.
    Images {
        images: Vec<crate::ImageRef>,
    },
    /// Files and folders the user attached to the preceding user message: shown as chips
    /// (name, size, type). The model got a reference line for each, not their content.
    Files {
        files: Vec<crate::FileRef>,
    },
    BashCommand {
        command: String,
        output: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
        truncated: bool,
    },
    /// One leg of the orchestrator <-> subagent exchange (`agent send`,
    /// `ask_parent`). The same exchange lands in both agents' transcripts,
    /// each under its own seq; a question's item is updated with its reply.
    AgentMessage {
        /// The subagent on the other end, in both transcripts.
        subagent: AgentId,
        subagent_name: String,
        direction: AgentMessageDirection,
        /// The message or the question, capped at [`AGENT_MESSAGE_CAP_CHARS`].
        text: String,
        /// How a question ended; `None` while it is open and for every send.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply: Option<AgentReply>,
    },
}

/// Cap of one orchestrator <-> subagent message or question (spec §6.4): what
/// one side can put into the other's context in a single exchange.
pub const AGENT_MESSAGE_CAP_CHARS: usize = 8_000;

/// Which way an [`TranscriptKind::AgentMessage`] went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentMessageDirection {
    /// `agent send`: the orchestrator wrote to the subagent.
    ToSubagent,
    /// `ask_parent`: the subagent asked the orchestrator and waits for it.
    Question,
}

/// How a subagent's question ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum AgentReply {
    /// The orchestrator answered with `agent send`; `text` is capped.
    Answered { text: String },
    /// The orchestrator ended a turn without answering; the subagent goes on
    /// with its own judgment.
    Unanswered,
    /// The orchestrator's turn failed with the question in it (or the
    /// question could not be delivered); the subagent goes on with its own
    /// judgment.
    Failed,
    /// The subagent was stopped (or its turn interrupted) while it waited.
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TranscriptItem {
    /// Monotonic per agent; the daemon assigns it and clients key deltas on it.
    pub seq: u64,
    pub agent: AgentId,
    pub ts_ms: u64,
    #[serde(flatten)]
    pub kind: TranscriptKind,
}

#[cfg(test)]
#[path = "transcript_tests.rs"]
mod transcript_tests;
