//! Provider defaults, transports, endpoint dialects and per-model settings.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{ProviderCompat, allowlist};
use crate::model::{Effort, ModelRoute};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderDefaults {
    /// `provider/model`.
    pub default: Option<String>,
    /// Effort of a new session. `None`: the default effort of the model's tier profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    /// Base idle timeout of a streaming response, scaled by effort.
    pub stream_idle_secs: u64,
    pub max_retries: u32,
    /// Max in-flight requests per provider across all agents (0 = unlimited).
    pub max_concurrent: u32,
    /// Time-to-live in seconds for cached model catalog (background refresh).
    pub catalog_ttl_secs: u64,
    pub proxy: Option<String>,
    /// Optional allowlist of `provider/model` (or `provider/*`) routes.
    /// Empty means every model from every configured provider is allowed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_models: Vec<String>,
    /// `[provider.codex]`: the saved usage resets of a ChatGPT login.
    pub codex: CodexConfig,
}

impl Default for ProviderDefaults {
    fn default() -> Self {
        Self {
            default: None,
            effort: None,
            stream_idle_secs: 180,
            max_retries: 5,
            max_concurrent: 64,
            catalog_ttl_secs: 86400,
            proxy: None,
            allowed_models: Vec::new(),
            codex: CodexConfig::default(),
        }
    }
}

/// `[provider.codex]`: when the daemon spends a saved usage reset by itself. A ChatGPT
/// plan banks resets that expire; redeeming one resets the Codex usage window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CodexConfig {
    /// Spend saved resets without asking: to get past a limit that blocks a turn, and
    /// before a credit expires. Off: only `/reset-usage` spends one.
    pub auto_redeem: bool,
    /// A blocked turn spends a credit only when the limit would stay for at least this
    /// many minutes: a short wait is not worth a scarce credit.
    pub min_blocked_minutes: u32,
    /// Credits automatic spending leaves unspent (one about to expire is exempt).
    pub keep_credits: u32,
    /// A credit expiring within this many hours is spent when the usage window is
    /// partly used (0 = only one expiring within 5 minutes).
    pub salvage_horizon_hours: u32,
}

impl Default for CodexConfig {
    fn default() -> Self {
        Self {
            auto_redeem: false,
            min_blocked_minutes: 60,
            keep_credits: 0,
            salvage_horizon_hours: 12,
        }
    }
}

impl ProviderDefaults {
    /// Whether `route` is permitted by `allowed_models` (empty = unrestricted).
    pub fn is_model_allowed(&self, route: &ModelRoute) -> bool {
        allowlist::is_model_allowed(&self.allowed_models, route)
    }

    /// Check `route` against `allowed_models`, returning a clear error message if refused.
    pub fn check_model_allowed(&self, route: &ModelRoute) -> Result<(), String> {
        allowlist::check_model_allowed(&self.allowed_models, route)
    }
}

/// `[transports]`: external agent-loop CLI transports (Claude Code, Antigravity).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TransportsConfig {
    pub claude: ClaudeTransportConfig,
    pub antigravity: AntigravityTransportConfig,
}

/// `[transports.claude]`: Claude Code CLI loop transport (`claude-sub`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClaudeTransportConfig {
    /// Executable name or path (resolved via `PATH` when bare).
    pub command: String,
    /// Maximum live Claude Code subprocesses kept warm at once; opening another
    /// evicts the oldest idle subprocess.
    pub max_live: usize,
    /// Keep Claude Code's built-in `WebSearch` tool enabled instead of Pled's `websearch`.
    pub native_web_search: bool,
}

impl Default for ClaudeTransportConfig {
    fn default() -> Self {
        Self {
            command: "claude".to_string(),
            max_live: 2,
            native_web_search: true,
        }
    }
}

/// Process management mode for `agy acp`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AntigravityProcessMode {
    /// Single-process on `agy >= 1.5.26` with HTTP MCP; else `--process-per-session` with LRU `max_live`.
    #[default]
    Auto,
    /// Force single-process (omit `--process-per-session`).
    Single,
    /// Force `--process-per-session`.
    PerSession,
}

impl AntigravityProcessMode {
    pub const OPTIONS: &'static [&'static str] = &["auto", "single", "per-session"];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Single => "single",
            Self::PerSession => "per-session",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "auto" => Some(Self::Auto),
            "single" => Some(Self::Single),
            "per-session" => Some(Self::PerSession),
            _ => None,
        }
    }
}

/// Transport used for Pled's client MCP server `p` inside `agy acp`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AntigravityMcpTransport {
    /// Prefer Streamable HTTP MCP when `mcpCapabilities.http == true`, else fallback to stdio `pled mcp-bridge`.
    #[default]
    Auto,
    /// Always use Streamable HTTP MCP.
    Http,
    /// Always use stdio `pled mcp-bridge`.
    Stdio,
}

impl AntigravityMcpTransport {
    pub const OPTIONS: &'static [&'static str] = &["auto", "http", "stdio"];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Http => "http",
            Self::Stdio => "stdio",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "auto" => Some(Self::Auto),
            "http" => Some(Self::Http),
            "stdio" => Some(Self::Stdio),
            _ => None,
        }
    }
}

/// Default isolated CLI subdirectory inside `~/.gemini/antigravity-cli/`.
pub const DEFAULT_ANTIGRAVITY_CLI_DIR_NAME: &str = "pled";
/// Default MCP tool timeout (seconds) for Antigravity (1 hour, parity with Claude).
pub const DEFAULT_ANTIGRAVITY_MCP_TOOL_TIMEOUT_SECS: u32 = 3600;

/// `[transports.antigravity]`: Antigravity ACP CLI loop transport (`antigravity`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AntigravityTransportConfig {
    /// Executable name or path (resolved via `PATH` when bare).
    pub command: String,
    /// Subcommand/flags passed to the executable (default `["acp"]`).
    pub args: Vec<String>,
    /// Keep Antigravity's built-in `search_web` tool enabled instead of Pled's `websearch`.
    pub native_web_search: bool,
    /// Maximum warm workers (per-session) or process slots (single-process). Default `2`.
    pub max_live: usize,
    /// Process mode (`auto`, `single`, `per-session`).
    pub process_mode: AntigravityProcessMode,
    /// MCP server transport (`auto`, `http`, `stdio`).
    pub mcp_transport: AntigravityMcpTransport,
    /// Subdirectory under `~/.gemini/antigravity-cli/` isolating `settings.json` and logs.
    /// Empty disables isolation.
    pub cli_dir_name: String,
    /// Timeout for MCP tool calls in seconds (default `3600`).
    pub mcp_tool_timeout_secs: u32,
}

impl Default for AntigravityTransportConfig {
    fn default() -> Self {
        Self {
            command: "agy".to_string(),
            args: vec!["acp".to_string()],
            native_web_search: true,
            max_live: 2,
            process_mode: AntigravityProcessMode::Auto,
            mcp_transport: AntigravityMcpTransport::Auto,
            cli_dir_name: DEFAULT_ANTIGRAVITY_CLI_DIR_NAME.to_string(),
            mcp_tool_timeout_secs: DEFAULT_ANTIGRAVITY_MCP_TOOL_TIMEOUT_SECS,
        }
    }
}

/// Deployment kind of a provider entry. This is the *name* of a wire dialect,
/// not a deployment: a self-hosted gateway is `openai` whatever host it runs
/// on, and the same OpenAI dialect serves a dozen unrelated vendors. New
/// dialects get their own [`ProviderDialect`]; this enum stays closed at the
/// five names Pled Harness shipped with, so an old `kind = "openai"` keeps loading
/// forever. Anything generic is spelled `openai-compatible`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    #[default]
    #[serde(alias = "openai")]
    OpenAi,
    /// The Anthropic Messages API, API-key auth only (see the `anthropic` dialect).
    Anthropic,
    Codex,
    Devin,
    #[serde(alias = "opencode")]
    OpenCode,
}

/// Wire protocol an adapter speaks: how a request body is shaped and how a
/// response stream is decoded. Deliberately *not* a deployment descriptor —
/// `base_url`, credentials, headers and timeouts are deployment and live in
/// [`ProviderConfig`], so a new host on an existing dialect needs no code.
///
/// `openai_compatible` is the default and the universal escape hatch: any
/// endpoint that speaks `/chat/completions` is reachable by declaration alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProviderDialect {
    // Spelled out rather than derived: `rename_all = "snake_case"` would make
    // this `open_ai_compatible`, which matches neither `as_str` nor `parse` and
    // is not what anyone would write in a config.
    #[default]
    #[serde(
        rename = "openai_compatible",
        alias = "openai",
        alias = "openai-compat"
    )]
    OpenAiCompatible,
    #[serde(rename = "anthropic")]
    Anthropic,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "devin")]
    Devin,
    #[serde(rename = "opencode_zen", alias = "opencode", alias = "opencode-zen")]
    OpenCodeZen,
    #[serde(rename = "deepgram")]
    Deepgram,
    #[serde(rename = "elevenlabs")]
    ElevenLabs,
}

impl ProviderDialect {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenAiCompatible => "openai_compatible",
            Self::Anthropic => "anthropic",
            Self::Codex => "codex",
            Self::Devin => "devin",
            Self::OpenCodeZen => "opencode_zen",
            Self::Deepgram => "deepgram",
            Self::ElevenLabs => "elevenlabs",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "openai_compatible" | "openai" | "openai-compat" => Some(Self::OpenAiCompatible),
            "anthropic" => Some(Self::Anthropic),
            "codex" => Some(Self::Codex),
            "devin" => Some(Self::Devin),
            "opencode_zen" | "opencode" => Some(Self::OpenCodeZen),
            "deepgram" => Some(Self::Deepgram),
            "elevenlabs" => Some(Self::ElevenLabs),
            _ => None,
        }
    }

    /// The dialect a legacy `kind = ...` entry means. Frozen: this mapping is
    /// the backward-compatibility contract for configs written before
    /// `dialect` existed.
    pub fn from_kind(kind: ProviderKind) -> Self {
        match kind {
            ProviderKind::OpenAi => Self::OpenAiCompatible,
            ProviderKind::Anthropic => Self::Anthropic,
            ProviderKind::Codex => Self::Codex,
            ProviderKind::Devin => Self::Devin,
            ProviderKind::OpenCode => Self::OpenCodeZen,
        }
    }

    /// Whether this wire dialect has a speech-to-text endpoint in `pled-harness-provider`.
    pub fn supports_stt(self) -> bool {
        match self {
            Self::OpenAiCompatible | Self::Deepgram | Self::ElevenLabs => true,
            Self::Anthropic | Self::Codex | Self::Devin | Self::OpenCodeZen => false,
        }
    }
}

/// Per-provider transport tuning. `None` means "inherit the global
/// `[provider]` default", so an axis that is absent changes nothing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderTimeouts {
    /// TCP connect timeout; `None` uses the adapter's own connect bound.
    pub connect_secs: Option<u64>,
    /// Idle timeout of a streaming response, before the effort scaling.
    pub stream_idle_secs: Option<u64>,
    /// `max_retries` override for this provider alone.
    pub max_retries: Option<u32>,
}

impl ProviderTimeouts {
    pub fn connect_secs_or(&self, fallback: u64) -> u64 {
        self.connect_secs.unwrap_or(fallback)
    }

    pub fn stream_idle_secs_or(&self, fallback: u64) -> u64 {
        self.stream_idle_secs.unwrap_or(fallback)
    }

    pub fn max_retries_or(&self, fallback: u32) -> u32 {
        self.max_retries.unwrap_or(fallback)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct ProviderConfig {
    #[serde(default)]
    pub kind: ProviderKind,
    /// Explicit wire dialect. `None` = derive from `kind` (see
    /// [`ProviderDialect::from_kind`]) — the path every pre-`dialect` config
    /// takes, so `kind` keeps working unchanged.
    pub dialect: Option<ProviderDialect>,
    /// e.g. `https://api.example.com/v1`
    pub base_url: String,
    /// Request path appended to `base_url`, e.g. `/chat/completions`. The single
    /// placeholder `{model}` is substituted per request, so an endpoint that
    /// routes by model (`/v1/models/{model}/generate`) is a config, not a fork.
    /// Empty/absent = the dialect's own default path.
    pub path: Option<String>,
    /// Optional speech-to-text endpoint path appended to `base_url`.
    pub stt_path: Option<String>,
    /// Optional full speech-to-text endpoint URL overriding `base_url` + `stt_path`.
    pub stt_url: Option<String>,
    pub api_key_env: Option<String>,
    pub api_key: Option<String>,
    /// Fetch `GET /models` for the picker.
    pub catalog: bool,
    pub models: Vec<ModelConfig>,
    /// Fallback context window for this provider's models that nobody knows.
    /// A model's window resolves as: its `[[models]]` `context_window`, then
    /// the provider's `/models` value for it, then the reference catalog's,
    /// then this, then `[context].default_context_window`. It never overrides
    /// a window something states for the model.
    pub context_window: Option<u32>,
    /// Send `reasoning_effort`. `None` = auto (send for models flagged as reasoning).
    pub reasoning: Option<bool>,
    /// Override the wire value per effort, e.g. `{ max = "xhigh" }`.
    pub effort_map: BTreeMap<String, String>,
    /// Merged into every request body.
    pub extra_body: Option<Value>,
    pub headers: BTreeMap<String, String>,
    pub proxy: Option<String>,
    /// Model used when a route names this provider without one.
    pub default_model: Option<String>,
    /// Higher wins when several providers could serve a bare model name.
    /// Absent = 0, and ties keep the alphabetically first id, so a config
    /// without priorities resolves exactly as it did before.
    pub priority: i32,
    /// Provider ids to try when this one can no longer serve a route (removed
    /// from the config, or unusable). Never a cycle: the registry walks the
    /// chain once, in declaration order.
    pub fallbacks: Vec<String>,
    pub timeouts: ProviderTimeouts,
    pub compat: ProviderCompat,
    /// Default ZDR policy for a metered API. A model pin or catalog statement
    /// wins. This cannot change the retention policy of a subscription.
    pub zdr: Option<bool>,
}

impl ProviderConfig {
    /// The dialect this entry speaks: the explicit one when set, else the one
    /// the legacy `kind` names.
    pub fn effective_dialect(&self) -> ProviderDialect {
        self.dialect
            .unwrap_or_else(|| ProviderDialect::from_kind(self.kind))
    }

    /// Whether this entry names a dialect explicitly (i.e. not derived from
    /// `kind`). Hot reload compares the whole entry, so this is only a
    /// diagnostic label.
    pub fn has_explicit_dialect(&self) -> bool {
        self.dialect.is_some()
    }

    /// Completion URL for `model`.
    ///
    /// `path` is the deployment half of the endpoint: a fixed suffix
    /// (`/chat/completions`) or a template whose `{model}` placeholder is
    /// filled with the model id (URL-escaped), so a gateway that routes per
    /// model is declared rather than forked. An empty `path` falls back to the
    /// dialect's default, which is what a config written before `path` existed
    /// does.
    pub fn completion_url(&self, dialect: ProviderDialect, model: &str) -> String {
        let base = self.base_url.trim_end_matches('/');
        let default = default_path(dialect);
        let path = self
            .path
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .unwrap_or(default);
        if path.contains("{model}") {
            return format!("{base}{}", path.replace("{model}", &percent_encode(model)));
        }
        format!("{base}{path}")
    }

    /// Catalog (`GET /models`) URL. Derived from `base_url` alone: the catalog
    /// lives next to the completion endpoint, and a provider that has no
    /// catalog simply never fetches one (`catalog = false`).
    pub fn models_url(&self) -> String {
        format!("{}/models", self.base_url.trim_end_matches('/'))
    }

    /// Speech-to-text endpoint URL for `dialect`. An explicit `stt_url` wins
    /// outright (e.g. Fireworks' dedicated audio host); otherwise `stt_path`
    /// (or the dialect's default STT path) is appended to `base_url`.
    pub fn stt_url_for(&self, dialect: ProviderDialect) -> String {
        if let Some(url) = self
            .stt_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
        {
            return url.to_string();
        }
        let base = self.base_url.trim_end_matches('/');
        let path = self
            .stt_path
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| default_stt_path(dialect));
        format!("{base}{path}")
    }

    /// The model a route `provider/` (or a bare id that lands here) means.
    pub fn default_model(&self) -> Option<&str> {
        self.default_model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
    }
}

/// The completion path a dialect uses when the config does not name one.
pub fn default_path(dialect: ProviderDialect) -> &'static str {
    match dialect {
        ProviderDialect::OpenAiCompatible => "/chat/completions",
        ProviderDialect::Anthropic => "/messages",
        ProviderDialect::Codex => "/responses",
        // Devin and OpenCode Zen speak the OpenAI shape.
        ProviderDialect::Devin | ProviderDialect::OpenCodeZen => "/chat/completions",
        ProviderDialect::Deepgram => "/listen",
        ProviderDialect::ElevenLabs => "/speech-to-text",
    }
}

/// The speech-to-text path a dialect uses when neither `stt_url` nor `stt_path` is set.
pub fn default_stt_path(dialect: ProviderDialect) -> &'static str {
    match dialect {
        ProviderDialect::OpenAiCompatible
        | ProviderDialect::Anthropic
        | ProviderDialect::Codex
        | ProviderDialect::Devin
        | ProviderDialect::OpenCodeZen => "/audio/transcriptions",
        ProviderDialect::Deepgram => "/listen",
        ProviderDialect::ElevenLabs => "/speech-to-text",
    }
}

/// Percent-encode the characters that would otherwise change the meaning of a
/// model id inside a URL path (slash included — a model id may contain one, as
/// on OpenRouter).
fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelConfig {
    pub id: String,
    pub display_name: Option<String>,
    pub context_window: Option<u32>,
    pub reasoning: Option<bool>,
    /// Effort levels the model supports (`efforts = ["low", "high"]`). `None`
    /// means every [`Effort`] is selectable (spec §6).
    pub efforts: Option<Vec<Effort>>,
    /// Hard cap on a single completion for this model. `None` = no cap beyond
    /// what the turn asked for.
    pub max_output_tokens: Option<u32>,
    /// Overrides the id-substring vision heuristic for this model.
    pub vision: Option<bool>,
    /// Overrides the model's detected kind (e.g. `kind = "stt"`).
    pub kind: Option<crate::model::ModelKind>,
    /// Overrides audio input detection for this model.
    pub audio: Option<bool>,
    /// `false` hides every tool from the model (chat-only deployments).
    pub supports_tools: Option<bool>,
    /// Pins the model's tier, overriding the daemon's rating.
    pub tier: Option<crate::model::ModelTier>,
    /// Pins a metered API model's ZDR status, not the channel's policy.
    pub zdr: Option<bool>,
}

impl ModelConfig {
    /// Effective image support for this model, falling back to the provider's
    /// own guess when the entry does not say.
    pub fn vision_or(&self, guessed: bool) -> bool {
        self.vision.unwrap_or(guessed)
    }

    /// Effective tool support; a model that says nothing accepts tools.
    pub fn tools_or(&self, default: bool) -> bool {
        self.supports_tools.unwrap_or(default)
    }
}
