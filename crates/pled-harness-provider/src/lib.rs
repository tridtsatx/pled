//! Model providers. [`OpenAiCompat`] serves every OpenAI-compatible `/chat/completions`
//! endpoint (OpenRouter, Kimi, Z.AI, OpenCode, Gemini via its OpenAI endpoint, OpenAI,
//! Ollama, LM Studio, custom gateways); `codex` speaks the OpenAI Responses API for the
//! ChatGPT login; `devin` is its own transport. [`ProviderRegistry`] resolves
//! `provider/model` routes from the config and the builtin table.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod anthropic;
mod budget;
pub mod builtin;
mod builtin_compat;
mod builtin_gateways;
mod builtin_overlay;
mod builtin_plans;
mod builtin_promos;
pub mod cache_board;
pub mod cache_hints;
pub mod cache_priors;
pub mod catalog_cache;
pub mod catalog_efforts;
#[cfg(test)]
mod catalog_flight_tests;
pub mod codex;
pub mod compat;
mod compat_cache;
pub mod deepgram;
pub mod devin;
pub mod dialect;
mod effort_fallback;
pub mod effort_updates;
pub mod elevenlabs;
pub mod error_body;
pub mod family;
mod governor;
pub mod image;
mod image_cache;
pub mod learned_efforts;
pub mod limits;
pub mod measured;
pub mod media;
pub mod mock;
pub mod model_meta;
pub mod openai_compat;
pub mod opencode;
mod post;
pub mod promo;
mod promo_parse;
pub mod prompt_cache;
pub mod reference;
pub mod registry;
mod registry_cache;
mod registry_tiers;
mod registry_transports;
mod request_body;
mod retry;
pub mod sse;
mod sse_typed;
mod stream_error;
pub mod stt;
pub mod tier;
mod timeouts;
pub mod transport;
pub mod vision;
mod wait;
pub mod zdr;

use std::borrow::Cow;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use async_trait::async_trait;
use futures::Stream;
use pled_harness_types::{Effort, Message, ModelInfo, StreamEvent, ToolDefinition};

pub use builtin::{BuiltinModel, BuiltinProvider, builtin_providers, find_builtin};
pub use catalog_cache::{
    CATALOG_CACHE_VERSION, CatalogCache, DEFAULT_CATALOG_TTL_SECS, DEFAULT_MAX_MODELS_PER_PROVIDER,
};
pub use compat::{
    Compat, MaxTokensField, ReasoningHistory, ReasoningWire, ToolIdRule, builtin_for_base_url,
};
pub use error_body::error_body_message;
pub use family::model_family;
pub use media::{MediaBackend, MediaGenRequest};
pub use mock::MockProvider;
pub use openai_compat::{OpenAiCompat, redact};
pub use registry::{MediaRouteTarget, ProviderRegistry, ReloadReport, SttRoute};
pub use retry::RetryBudget;
pub use stt::{SttRequest, SttSession, SttStreamEvent, SttStreamInput};
pub use transport::TransportProvider;
pub use wait::WaitObserver;

pub type EventStream = Pin<Box<dyn Stream<Item = Result<StreamEvent, ProviderError>> + Send>>;

pub const DEFAULT_PROVIDER_CONCURRENCY: usize = 128;
pub const MAX_PROVIDER_CONCURRENCY: usize = 1024;
pub const PROVIDER_QUEUE_ITEM_LIMIT: usize = 4096;
pub const PROVIDER_QUEUE_BYTE_LIMIT: u64 = 64 * 1024 * 1024;

static PROVIDER_CONCURRENCY: AtomicUsize = AtomicUsize::new(DEFAULT_PROVIDER_CONCURRENCY);
static PROVIDER_QUEUE_ITEMS: AtomicUsize = AtomicUsize::new(PROVIDER_QUEUE_ITEM_LIMIT);
static PROVIDER_QUEUE_BYTES: AtomicU64 = AtomicU64::new(PROVIDER_QUEUE_BYTE_LIMIT);

/// Admission control applied to every provider account: at most `max_concurrency`
/// requests in flight (the ceiling of the adaptive limit, see `governor`), the rest
/// parked in a FIFO queue bounded by items and bytes.
/// A zero queue cap never waits — it rejects instead.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProviderLimits {
    pub max_concurrency: usize,
    pub max_queue_items: usize,
    pub max_queue_bytes: u64,
}

impl Default for ProviderLimits {
    fn default() -> Self {
        Self {
            max_concurrency: DEFAULT_PROVIDER_CONCURRENCY,
            max_queue_items: PROVIDER_QUEUE_ITEM_LIMIT,
            max_queue_bytes: PROVIDER_QUEUE_BYTE_LIMIT,
        }
    }
}

impl ProviderLimits {
    pub fn new(
        max_concurrency: usize,
        max_queue_items: usize,
        max_queue_bytes: u64,
    ) -> Result<Self, ProviderError> {
        let limits = Self {
            max_concurrency,
            max_queue_items,
            max_queue_bytes,
        };
        if max_concurrency == 0 || max_concurrency > MAX_PROVIDER_CONCURRENCY {
            return Err(ProviderError::Config(format!(
                "provider concurrency must be between 1 and {MAX_PROVIDER_CONCURRENCY}"
            )));
        }
        Ok(limits)
    }

    pub fn with_concurrency(max_concurrency: usize) -> Result<Self, ProviderError> {
        Self::new(
            max_concurrency,
            PROVIDER_QUEUE_ITEM_LIMIT,
            PROVIDER_QUEUE_BYTE_LIMIT,
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompletionRequest {
    pub model: String,
    /// Static system prompt first (prefix cache), dynamic part second.
    pub system_static: String,
    pub system_dynamic: String,
    /// Shared message refs: `History::for_model` hands over refcount bumps
    /// instead of deep-cloning every content block on each model step, and a
    /// request clone (mock capture, retry state) is cheap for the same reason.
    /// Providers only ever read them.
    pub messages: Vec<Arc<Message>>,
    pub tools: Vec<ToolDefinition>,
    pub effort: Option<Effort>,
    pub max_output_tokens: Option<u32>,
    /// Stable id of the conversation thread; providers may use it for
    /// routing/prompt-cache affinity; never user-visible.
    pub cache_key: Option<String>,
    /// Indices into `messages` after which the client wants a cache breakpoint, besides the
    /// system prompt and the end of the request (which providers with explicit
    /// breakpoints always mark). Ascending, no duplicates; an index outside `messages` is
    /// ignored. A provider with a breakpoint limit keeps the newest ones; a provider that
    /// caches implicitly ignores the field (table in [`crate::cache_hints`]).
    pub cache_breakpoints: Vec<usize>,
    /// Set when the history was cut in the middle: index into `messages` of the first
    /// message that follows the cut. Reasoning blocks from that message on were produced
    /// for a prefix that no longer exists, so a provider that validates them drops them
    /// (Anthropic thinking signatures); the reasoning before the cut stays.
    pub history_cut_at: Option<usize>,
    /// Told when the request waits before it streams (retry backoff, a full
    /// account queue). `Default` reports nowhere.
    pub wait_observer: WaitObserver,
}

impl CompletionRequest {
    /// Rough input size (`estimate_tokens`): messages, system prompt and tool
    /// definitions — what accounts for a request whose usage never arrived.
    pub fn estimate_input_tokens(&self) -> u32 {
        self.messages
            .iter()
            .map(|message| message.estimate_tokens())
            .chain(self.tools.iter().map(ToolDefinition::estimate_tokens))
            .fold(0, u32::saturating_add)
            .saturating_add(pled_harness_types::estimate_tokens(&self.system_static))
            .saturating_add(pled_harness_types::estimate_tokens(&self.system_dynamic))
    }
}

/// Wrap fixture messages in the shared references a request carries.
#[cfg(test)]
pub(crate) fn shared(messages: Vec<Message>) -> Vec<Arc<Message>> {
    messages.into_iter().map(Arc::new).collect()
}

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("configuration: {0}")]
    Config(String),
    #[error("authentication failed: {0}")]
    Auth(String),
    #[error("rate limited: {0}")]
    RateLimited(String),
    /// The plan's usage window is spent (ChatGPT/Codex 429 `usage_limit_reached`):
    /// not retried, since waiting out a window takes hours. `resets_at` is when it
    /// opens again, Unix seconds, when the server said.
    #[error("rate limited: {message}")]
    UsageLimit {
        message: String,
        resets_at: Option<i64>,
    },
    #[error("request failed ({status}): {message}")]
    Http { status: u16, message: String },
    #[error("transport: {0}")]
    Transport(String),
    #[error("stream idle for {0}s")]
    IdleTimeout(u64),
    #[error("blocked by content policy: {0}")]
    ContentPolicy(String),
    #[error("context length exceeded: {0}")]
    ContextLength(String),
    #[error("request rejected: {0}")]
    Rejected(String),
    #[error("malformed response: {0}")]
    Malformed(String),
    #[error("cancelled")]
    Cancelled,
    /// A geo block (HTTP 451, or a 403 with region wording): the credential is
    /// fine, the network region is not. Not retried; a proxy is the fix.
    #[error("region blocked: {}", region_hint(provider))]
    RegionBlocked { provider: String },
    /// The server never answered: no response headers, or no first byte.
    /// Retried like any transient failure.
    #[error("no response from {}: no {} within {secs}s", provider_or_server(provider), stage.as_str())]
    NoResponse {
        provider: String,
        stage: ResponseStage,
        secs: u64,
    },
}

/// What a request was still waiting for when it gave up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResponseStage {
    /// The HTTP status line and headers.
    Headers,
    /// The first byte of the response body.
    FirstByte,
}

impl ResponseStage {
    pub fn as_str(self) -> &'static str {
        match self {
            ResponseStage::Headers => "response headers",
            ResponseStage::FirstByte => "first byte",
        }
    }
}

/// The actionable text of [`ProviderError::RegionBlocked`]; `provider` is the
/// display name shown in Settings → Providers (empty = not known here).
fn region_hint(provider: &str) -> String {
    if provider.is_empty() {
        "this provider is not available from your network region — set a proxy for it in \
         Settings → Providers → (the provider) → Proxy"
            .to_string()
    } else {
        format!(
            "{provider} is not available from your network region — set a proxy for this \
             provider in Settings → Providers → {provider} → Proxy"
        )
    }
}

fn provider_or_server(provider: &str) -> &str {
    if provider.is_empty() {
        "the server"
    } else {
        provider
    }
}

/// The name Settings → Providers shows for provider `id` (the auth catalog's
/// display name, then the built-in display name, else the id itself).
pub(crate) fn provider_label(id: &str) -> String {
    pled_harness_auth::catalog::find(id)
        .map(|p| p.display_name.to_string())
        .or_else(|| builtin::find_builtin(id).map(|b| b.display_name.to_string()))
        .unwrap_or_else(|| id.to_string())
}

impl ProviderError {
    /// Stable name of the variant (telemetry's error kinds): never the message, which
    /// can quote the user's text or a server's reply.
    pub fn kind(&self) -> &'static str {
        match self {
            ProviderError::Config(_) => "provider_config",
            ProviderError::Auth(_) => "provider_auth",
            ProviderError::RateLimited(_) => "provider_rate_limited",
            ProviderError::UsageLimit { .. } => "provider_usage_limit",
            ProviderError::Http { .. } => "provider_http",
            ProviderError::Transport(_) => "provider_transport",
            ProviderError::IdleTimeout(_) => "provider_idle_timeout",
            ProviderError::ContentPolicy(_) => "provider_content_policy",
            ProviderError::ContextLength(_) => "provider_context_length",
            ProviderError::Rejected(_) => "provider_rejected",
            ProviderError::Malformed(_) => "provider_malformed",
            ProviderError::Cancelled => "provider_cancelled",
            ProviderError::RegionBlocked { .. } => "provider_region_blocked",
            ProviderError::NoResponse { .. } => "provider_no_response",
        }
    }

    /// Worth retrying with backoff (transport, 429, 5xx, idle timeout).
    pub fn is_retryable(&self) -> bool {
        match self {
            ProviderError::RateLimited(_)
            | ProviderError::Transport(_)
            | ProviderError::IdleTimeout(_)
            | ProviderError::NoResponse { .. } => true,
            ProviderError::Http { status, .. } => *status >= 500,
            ProviderError::Config(_)
            | ProviderError::Auth(_)
            | ProviderError::ContentPolicy(_)
            | ProviderError::ContextLength(_)
            | ProviderError::Rejected(_)
            | ProviderError::Malformed(_)
            | ProviderError::Cancelled
            | ProviderError::UsageLimit { .. }
            | ProviderError::RegionBlocked { .. } => false,
        }
    }

    /// Fill in the provider name where the layer that built the error did not
    /// know it (the transport knows the status, the provider knows its name).
    pub(crate) fn named(self, name: &str) -> Self {
        match self {
            ProviderError::RegionBlocked { provider } if provider.is_empty() => {
                ProviderError::RegionBlocked {
                    provider: name.to_string(),
                }
            }
            ProviderError::NoResponse {
                provider,
                stage,
                secs,
            } if provider.is_empty() => ProviderError::NoResponse {
                provider: name.to_string(),
                stage,
                secs,
            },
            other => other,
        }
    }
}

/// A reading of every live provider governor: in-flight and queued requests,
/// high-water marks, refusals, cooldowns, and how long callers waited for a
/// permit. Cheap enough for a request handler, and the thing to look at first
/// when a session with many agents feels slow — a non-zero wait says the
/// concurrency ceiling is the binding constraint rather than the model.
pub fn provider_stats() -> pled_harness_types::ProviderStats {
    governor::provider_stats()
}

pub fn provider_concurrency_ceiling() -> usize {
    PROVIDER_CONCURRENCY.load(Ordering::Acquire)
}

pub fn provider_limits() -> ProviderLimits {
    ProviderLimits {
        max_concurrency: provider_concurrency_ceiling(),
        max_queue_items: PROVIDER_QUEUE_ITEMS.load(Ordering::Acquire),
        max_queue_bytes: PROVIDER_QUEUE_BYTES.load(Ordering::Acquire),
    }
}

pub fn apply_provider_limits(limits: ProviderLimits) -> Result<ProviderLimits, ProviderError> {
    ProviderLimits::new(
        limits.max_concurrency,
        limits.max_queue_items,
        limits.max_queue_bytes,
    )?;
    PROVIDER_CONCURRENCY.store(limits.max_concurrency, Ordering::Release);
    PROVIDER_QUEUE_ITEMS.store(limits.max_queue_items, Ordering::Release);
    PROVIDER_QUEUE_BYTES.store(limits.max_queue_bytes, Ordering::Release);
    governor::apply_provider_limits(limits);
    Ok(limits)
}

pub fn set_provider_concurrency_ceiling(limit: usize) -> Result<usize, ProviderError> {
    let limits = apply_provider_limits(ProviderLimits::with_concurrency(limit)?)?;
    Ok(limits.max_concurrency)
}

#[async_trait]
pub trait Provider: Send + Sync {
    /// Registry key (`bubna`, `ollama`).
    fn id(&self) -> &str;
    /// Public telemetry label only when this instance targets its builtin endpoint.
    /// Custom adapters and local models are private by default.
    fn telemetry_provider(&self) -> Option<&'static str> {
        None
    }
    /// Retry transient failures only until the stream commits its first output.
    async fn complete(&self, req: CompletionRequest) -> Result<EventStream, ProviderError>;
    /// Live catalog (`GET /models`) merged with configured models.
    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError>;
    /// Live catalog fetch, bypassing any provider-internal cache.
    async fn refresh_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        self.list_models().await
    }
    /// Restore request-time capabilities when the registry serves a persisted
    /// catalog without fetching it through this transport.
    fn restore_catalog(&self, _models: &[ModelInfo]) {}
    /// Static fallback when a live catalog fetch has never succeeded.
    fn fallback_models(&self) -> Vec<ModelInfo> {
        Vec::new()
    }
    /// Static knowledge about a model (context window, reasoning) without a network call.
    fn model_info(&self, model: &str) -> ModelInfo;
    /// Superseded by [`provider_stats`]: admission is per account, not per provider,
    /// so no provider reports a depth any more. Kept until its last caller moves.
    fn queue_depth(&self) -> usize {
        0
    }
    /// The name the model sees for the native tool `name`: what this provider
    /// puts in the request's tool schemas. Prompt text that names tools must
    /// go through it, or it names tools the model was never offered.
    fn wire_tool_name<'a>(&self, name: &'a str) -> Cow<'a, str> {
        Cow::Borrowed(name)
    }
    /// How long a prompt prefix stays cached after its last write or reuse
    /// ([`prompt_cache`]); `None` when the vendor documents no lifetime for what
    /// Pled Harness sends, which keeps the idle keep-warm inert for the model.
    fn prompt_cache_ttl(&self, _model: &str) -> Option<std::time::Duration> {
        None
    }
    /// What the vendor documents about the prompt cache behind `model` (granularity,
    /// lifetime, minimum size, what a mid-history edit costs: [`cache_hints`]); `None`
    /// when unknown. A prior only: the economy's calibration overrides it.
    fn cache_profile_hint(&self, _model: &str) -> Option<pled_harness_types::CacheProfile> {
        None
    }
    /// Whether requests to `model` can replay reasoning, even just in a tool loop.
    /// Only then can a history cut lose reasoning (the `mid_edit` of the cache
    /// profile); a wire that never sends it has nothing to lose.
    fn resends_reasoning(&self, _model: &str) -> bool {
        false
    }
    /// Default reasoning effort for `model` when the provider/transport states
    /// one; `None` falls back to the session's configured effort.
    fn default_effort(&self, _model: &str) -> Option<Effort> {
        None
    }
    /// Cache-safe mid-conversation effort wire format supported by `model`, if any.
    fn effort_update_wire(&self, _model: &str) -> Option<effort_updates::EffortUpdateWire> {
        None
    }
    /// Whether `model` supports changing reasoning effort mid-conversation without
    /// busting the prompt cache.
    fn supports_effort_updates(&self, model: &str) -> bool {
        self.effort_update_wire(model).is_some()
    }
    /// External agent-loop transport when this provider runs its loop inside a
    /// vendor CLI (Claude Code, Antigravity) instead of HTTP [`Self::complete`].
    fn loop_transport(&self) -> Option<Arc<dyn pled_harness_transport::LoopTransport>> {
        None
    }
    /// Whether this provider lists the virtual Fusion model
    /// ([`pled_harness_types::FUSION_MODEL_ID`]) and so accepts a lead + sidekick
    /// pairing. Devin only.
    fn supports_fusion(&self) -> bool {
        false
    }
    /// Open the connection to the endpoint before the first request (DNS, TCP,
    /// TLS), so a session's first turn skips the handshake. HTTP transports
    /// override it; see `pled_harness_net::HttpClient::prewarm`.
    async fn prewarm(&self) {}
    /// Subscription usage windows from the provider's usage endpoint
    /// ([`limits`]); `Ok(None)` when it has none. Providers that report them in
    /// reply headers do it through [`WaitObserver`] instead.
    async fn fetch_rate_limits(
        &self,
    ) -> Result<Option<Vec<pled_harness_types::RateWindowInfo>>, ProviderError> {
        Ok(None)
    }
    /// Monetary credit/balance snapshot for pay-per-token providers
    /// ([`limits`]); `Ok(None)` when unsupported or unavailable.
    async fn fetch_balance(
        &self,
    ) -> Result<Option<pled_harness_types::usage_overview::ProviderBalanceInfo>, ProviderError>
    {
        Ok(None)
    }
    /// Whether the plan behind this provider banks saved usage resets (a ChatGPT
    /// login does): a cheap check, no request.
    fn has_reset_credits(&self) -> bool {
        false
    }
    /// The saved usage resets of the plan behind this provider
    /// ([`limits::codex_resets`]); `Ok(None)` when it has none (not a ChatGPT login).
    async fn reset_credits(
        &self,
    ) -> Result<Option<pled_harness_types::ResetCredits>, ProviderError> {
        Ok(None)
    }
    /// Spend a saved usage reset: `credit_id`, else the soonest-expiring one.
    /// `Ok(None)` when the provider has none. The reply carries no list.
    async fn redeem_reset_credit(
        &self,
        _credit_id: Option<&str>,
    ) -> Result<Option<pled_harness_types::ResetRedeemed>, ProviderError> {
        Ok(None)
    }
    /// Whether this provider accepts speech-to-text requests.
    fn supports_stt(&self) -> bool {
        false
    }
    /// Whether `model` supports real-time WebSocket STT streaming.
    fn supports_stt_stream(&self, _model: &str) -> bool {
        false
    }
    /// Batch speech-to-text transcription for PCM16 mono audio.
    async fn transcribe(&self, _req: SttRequest) -> Result<String, ProviderError> {
        Err(ProviderError::Config(format!(
            "provider '{}' does not support speech-to-text",
            self.id()
        )))
    }
    /// Open a real-time WebSocket STT streaming session.
    async fn start_stt_stream(&self, _req: SttRequest) -> Result<SttSession, ProviderError> {
        Err(ProviderError::Config(format!(
            "provider '{}' does not support streaming speech-to-text",
            self.id()
        )))
    }
    /// Whether this provider supports image or video generation of `kind`.
    fn supports_media(&self, _kind: pled_harness_types::media::MediaKind) -> bool {
        false
    }
    /// Generate an image or video asset and save it to disk.
    async fn generate_media(
        &self,
        req: crate::media::MediaGenRequest,
    ) -> Result<pled_harness_types::media::MediaGenResult, ProviderError> {
        Err(ProviderError::Config(format!(
            "provider '{}' does not support {} generation",
            self.id(),
            req.kind.as_str()
        )))
    }
}
