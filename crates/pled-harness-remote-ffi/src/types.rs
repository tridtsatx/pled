//! UniFFI records, enums, error type, and callback interfaces for native mobile clients.

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum RcError {
    #[error("invalid argument: {reason}")]
    InvalidArgument { reason: String },
    #[error("not connected to a host")]
    NotConnected,
    #[error("host is not paired: {host}")]
    NotPaired { host: String },
    #[error("key vault error: {reason}")]
    Vault { reason: String },
    #[error("daemon error: {reason}")]
    Daemon { reason: String },
    #[error("remote error: {reason}")]
    Remote { reason: String },
    #[error("io error: {reason}")]
    Io { reason: String },
    #[error("protocol error: {reason}")]
    Protocol { reason: String },
    #[error("unexpected error: {reason}")]
    Unexpected { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum RcConnectionState {
    Disconnected {
        reason: Option<String>,
    },
    Connecting {
        host_name: String,
    },
    Connected {
        host_name: String,
        machine_name: Option<String>,
        daemon_version: String,
    },
    Reconnecting {
        host_name: String,
        attempt: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RcHostInfo {
    pub name: String,
    pub relay_url: String,
    pub room_id: String,
    pub device_name: String,
    pub machine_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RcSessionMeta {
    pub id: String,
    pub name: Option<String>,
    pub title: String,
    pub cwd: String,
    pub git_branch: Option<String>,
    pub git_dirty: Option<bool>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub provider: String,
    pub model: String,
    pub effort: String,
    pub mode: String,
    pub first_prompt: Option<String>,
    pub pinned: bool,
    pub parent_session: Option<String>,
    pub branched_from_seq: Option<u64>,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RcTranscriptItem {
    pub seq: u64,
    pub agent: String,
    pub ts_ms: u64,
    pub kind: String,
    pub text: String,
    pub complete: bool,
    pub call_id: Option<String>,
    pub tool_name: Option<String>,
    pub title: Option<String>,
    pub status: Option<String>,
    pub duration_ms: Option<u64>,
    pub exit_code: Option<i32>,
    pub truncated: bool,
    /// Full serialized `pled_harness_types::TranscriptItem` JSON for lossless rendering.
    pub json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RcAttachment {
    pub mime: String,
    pub bytes: Vec<u8>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RcPermissionRequest {
    pub id: String,
    pub agent: String,
    pub agent_name: String,
    pub call_id: String,
    pub tool: String,
    pub title: String,
    pub detail: String,
    pub risk: Option<String>,
    pub created_at_ms: u64,
    pub project_rule: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RcPermissionDecision {
    AllowOnce,
    AllowSession,
    AllowProject,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RcQuestionOption {
    pub label: String,
    pub description: String,
    pub recommended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RcQuestionRequest {
    pub id: String,
    pub agent: String,
    pub agent_name: String,
    pub call_id: String,
    pub header: String,
    pub question: String,
    pub options: Vec<RcQuestionOption>,
    pub multi_select: bool,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RcQuestionAnswer {
    pub selected: Vec<u32>,
    pub free_text: Option<String>,
    pub cancelled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RcModelInfo {
    pub provider: String,
    pub model: String,
    pub display_name: String,
    pub context_window: u32,
    pub supports_images: bool,
    pub supports_reasoning: bool,
    pub supported_efforts: Vec<String>,
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RcTaskInfo {
    pub id: String,
    pub session: String,
    pub owner: String,
    pub label: String,
    pub command: String,
    pub cwd: String,
    pub status: String,
    pub backgrounded: bool,
    pub exit_code: Option<i32>,
    pub started_at_ms: u64,
    pub ended_at_ms: Option<u64>,
    pub percent: Option<f32>,
    pub progress_message: Option<String>,
    pub warnings: u32,
    pub errors: u32,
    pub output_bytes: u64,
    pub acked: bool,
    pub timed_out: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RcAuthInfo {
    pub id: String,
    pub display_name: String,
    pub auth_kind: String,
    pub detail: String,
    pub recommended: bool,
    pub state: String,
    pub reason: Option<String>,
    pub accounts: Vec<String>,
    pub active: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RcUploadedFile {
    pub hash: String,
    pub name: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RcHistoryPage {
    pub items: Vec<RcTranscriptItem>,
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RcSnapshot {
    pub connection: RcConnectionState,
    pub meta: Option<RcSessionMeta>,
    pub transcript: Vec<RcTranscriptItem>,
    pub has_more_history: bool,
    pub pending_permissions: Vec<RcPermissionRequest>,
    pub pending_questions: Vec<RcQuestionRequest>,
    pub tasks: Vec<RcTaskInfo>,
    pub turn_active: bool,
    pub seq: u64,
}

/// Platform-backed authenticated encryption (Android Keystore / iOS Keychain) adapted to
/// `pled_harness_remote_client::IdentityCipher`.
#[uniffi::export(callback_interface)]
pub trait KeyVault: Send + Sync {
    fn seal(&self, plain: Vec<u8>) -> Result<Vec<u8>, RcError>;
    fn unseal(&self, cipher: Vec<u8>) -> Result<Vec<u8>, RcError>;
}

/// Push event sink invoked from the engine's internal event forwarder task.
#[uniffi::export(callback_interface)]
pub trait RcEventListener: Send + Sync {
    fn on_connection_state(&self, state: RcConnectionState);
    fn on_sessions_changed(&self, sessions: Vec<RcSessionMeta>);
    fn on_session_status(&self, session_id: String, status: String);
    fn on_transcript_update(&self, items: Vec<RcTranscriptItem>);
    fn on_permission_request(&self, request: RcPermissionRequest);
    fn on_question_request(&self, request: RcQuestionRequest);
    fn on_task_update(&self, task: RcTaskInfo);
    fn on_models_updated(&self, models: Vec<RcModelInfo>);
    fn on_auth_updated(&self, auth: RcAuthInfo);
    fn on_error(&self, message: String);
}
