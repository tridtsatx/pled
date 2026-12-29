//! Loop transports: Pled Harness sessions whose agent loop runs inside an official
//! agent CLI (Claude Code, Antigravity) while the tools and the system prompt
//! stay Pled Harness's.
//!
//! The CLI owns the loop: it streams the model's text, calls Pled Harness's tools
//! through an MCP server the daemon serves (reached via `pled mcp-bridge`),
//! and decides when the turn ends. Pled Harness renders the stream, executes every
//! tool call with its own permissions and caps, meters usage and owns
//! compaction (a fresh external session seeded with Pled Harness's summary).
//!
//! Design: `docs/superpowers/specs/2026-12-08-loop-transports-design.md`.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

use std::path::PathBuf;
use std::pin::Pin;

use async_trait::async_trait;
use futures::Stream;
use pled_harness_types::{CallId, Effort, StopReason, StreamEvent, Usage};

pub mod antigravity;
pub mod claude;
mod env;
pub mod error;
mod launcher;
mod process;

pub use error::TransportError;

/// Stable provider ids of the two transports (also their auth-catalog ids).
pub const CLAUDE_ID: &str = "claude-sub";
pub const ANTIGRAVITY_ID: &str = "antigravity";

/// Name of the MCP server Pled Harness registers in the CLI. Claude Code exposes the
/// tools to the model as `mcp__<SERVER>__<tool>`.
pub const MCP_SERVER_NAME: &str = "p";

/// One model a transport offers, as the picker shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct TransportModel {
    /// Id Pled Harness routes with (`provider/id`). Effort is NOT baked in: a CLI that
    /// encodes effort in its own ids (Antigravity `gemini-4-neon-high`) folds
    /// them into one model with `efforts`.
    pub id: String,
    pub display_name: String,
    /// Efforts the CLI accepts for this model, lowest first. Empty = no knob.
    pub efforts: Vec<Effort>,
    pub default_effort: Option<Effort>,
    pub context_window: Option<u32>,
}

/// Whether the CLI can be used right now (Settings → Providers row). Serialized
/// into the daemon's `transport-status.json` so the last probe survives a restart.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TransportStatus {
    pub installed: bool,
    pub version: Option<String>,
    /// `None` = could not tell without spending a request.
    pub signed_in: Option<bool>,
    /// One short line for the UI ("Claude Code 2.1.326 · claude.ai").
    pub detail: String,
    /// What the user runs to sign in (`claude auth login`), shown with a copy button.
    pub login_hint: String,
}

/// Pled Harness's system prompt, split the way Pled Harness builds it: `stable` is the
/// byte-stable prefix (cache), `dynamic` the per-session part.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemPrompt {
    pub stable: String,
    pub dynamic: String,
}

/// Optional in-process Streamable HTTP MCP endpoint serving Pled's tools directly
/// (avoids spawning `pled mcp-bridge` per session on transports that support HTTP MCP).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpHttpEndpoint {
    pub url: String,
    pub bearer_token: String,
}

/// How the CLI starts Pled Harness's MCP server: a stdio command (normally
/// `pled mcp-bridge --socket <per-agent socket>`) and optional Streamable HTTP endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpServerSpec {
    pub command: PathBuf,
    pub args: Vec<String>,
    /// Tool names exactly as the MCP server lists them (unprefixed). The
    /// transport allow-lists them in the CLI; nothing else may run.
    pub tools: Vec<String>,
    /// Optional loopback Streamable HTTP endpoint registered on `Core::http_mcp_hub()`.
    pub http: Option<McpHttpEndpoint>,
}

/// Everything needed to open (or resume) one external session.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionSpec {
    pub cwd: PathBuf,
    pub model: String,
    pub effort: Option<Effort>,
    pub system: SystemPrompt,
    pub mcp: McpServerSpec,
    /// When `true`, the CLI keeps only its own built-in web search tool enabled
    /// alongside Pled Harness's MCP server (`p`); all other built-in CLI tools
    /// stay disabled.
    pub native_web_search: bool,
    /// External session id to resume (persisted by Pled Harness from
    /// [`TransportEvent::ExternalSessionId`]).
    pub resume: Option<String>,
    /// Parent external session id to fork natively (`session/fork`), mutually exclusive with `resume`.
    pub fork_from: Option<String>,
    /// Text that opens a fresh external session after Pled Harness compacted or the
    /// user switched model: Pled Harness's summary of the conversation so far. Sent
    /// as the first user message, before the next real one.
    pub seed: Option<String>,
}

/// An image the user attached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageInput {
    pub media_type: String,
    pub data_base64: String,
}

/// One user message for the external loop.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserInput {
    pub text: String,
    pub images: Vec<ImageInput>,
}

/// Subscription quota window the CLI reported (Claude Code `rate_limit_event`).
#[derive(Clone, Debug, PartialEq)]
pub struct RateWindow {
    /// `five_hour` | `seven_day` | the CLI's own label.
    pub id: String,
    /// 0.0..=1.0
    pub utilization: f64,
    /// Unix seconds, when known.
    pub resets_at: Option<i64>,
}

/// What a turn streams back.
#[derive(Clone, Debug, PartialEq)]
pub enum TransportEvent {
    /// Model output in Pled Harness's own stream vocabulary. Tool calls appear here
    /// for display order only; Pled Harness executes them when they arrive through
    /// its MCP server, never from this stream.
    Stream(StreamEvent),
    /// The CLI's id for this session; persist it to resume later.
    ExternalSessionId(String),
    RateLimit(Vec<RateWindow>),
    /// Context occupancy, not a model request or a billable token count.
    ContextTokens(u64),
    /// Authoritative context window capacity reported live by the CLI (e.g. ACP `usage_update.size`).
    ContextWindow(u32),
    /// A loop total reported before an error instead of a successful `TurnEnd`.
    TurnUsage(Usage),
    /// Result of a tool executed natively by the CLI itself (never routed
    /// through Pled's MCP server), e.g. `WebSearch` or `search_web`.
    NativeToolResult {
        call_id: CallId,
        output: String,
        is_error: bool,
    },
    /// The external loop finished the turn. `usage` sums every model request
    /// of the turn.
    TurnEnd {
        stop: StopReason,
        usage: Usage,
    },
}

pub type TurnStream = Pin<Box<dyn Stream<Item = Result<TransportEvent, TransportError>> + Send>>;

/// Told when a transport stops an idle CLI process to stay under its cap; the
/// session resumes transparently on its next turn.
pub type EvictObserver = std::sync::Arc<dyn Fn(EvictNotice) + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvictNotice {
    pub transport: String,
    /// External session id of the stopped process.
    pub external_id: Option<String>,
    pub cap: usize,
}

/// One external agent CLI family.
#[async_trait]
pub trait LoopTransport: Send + Sync {
    /// [`CLAUDE_ID`] or [`ANTIGRAVITY_ID`].
    fn id(&self) -> &str;

    /// Is the CLI installed and signed in. Cheap; never spends a model request.
    async fn status(&self) -> TransportStatus;

    /// Subscription usage windows reported out-of-band by the CLI (e.g. `agy usage --json`).
    async fn fetch_rate_limits(&self) -> Result<Option<Vec<RateWindow>>, TransportError> {
        Ok(None)
    }

    /// Models the CLI offers (may start the CLI once and cache the answer).
    async fn models(&self) -> Result<Vec<TransportModel>, TransportError>;

    /// The models the CLI is known to offer without starting it: a pure list the
    /// picker can show at once while [`Self::models`] has not run. Empty when
    /// only the CLI itself can tell (Antigravity).
    fn static_models(&self) -> Vec<TransportModel> {
        Vec::new()
    }

    /// Name of the CLI's own built-in web search tool when kept enabled via
    /// [`SessionSpec::native_web_search`], or `None` if unsupported.
    fn native_web_search_tool(&self) -> Option<&'static str> {
        None
    }

    /// Open a session. Lazy: may defer spawning until the first `send`.
    async fn open(&self, spec: SessionSpec) -> Result<Box<dyn TransportSession>, TransportError>;
}

/// A live (or resumable) external session.
#[async_trait]
pub trait TransportSession: Send + Sync {
    /// The CLI's session id once known.
    fn external_id(&self) -> Option<String>;

    /// Run one user turn. The stream ends after [`TransportEvent::TurnEnd`] or
    /// an error. Respawns an evicted process (resume) transparently.
    async fn send(&self, input: UserInput) -> Result<TurnStream, TransportError>;

    /// Stop the running turn (Claude Code control `interrupt`, ACP `session/cancel`).
    async fn interrupt(&self) -> Result<(), TransportError>;

    /// Switch model/effort inside the same external session when the CLI
    /// supports it; `Err(TransportError::Unsupported)` = caller reseeds.
    async fn set_model(&self, model: &str, effort: Option<Effort>) -> Result<(), TransportError>;

    /// End the session and release its process.
    async fn close(&self);

    /// Whether this transport accepts a new user message while a turn is active.
    fn supports_mid_turn_steer(&self) -> bool {
        false
    }

    /// Inject a steering message into the currently running turn. Returning `Err`
    /// means it was not delivered and the caller must keep it for post-turn delivery.
    async fn steer(&self, _input: UserInput) -> Result<(), TransportError> {
        Err(TransportError::Unsupported(
            "mid-turn steering is not supported by this transport",
        ))
    }
}
