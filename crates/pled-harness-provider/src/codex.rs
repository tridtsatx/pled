//! OpenAI Responses API transport (Codex CLI over ChatGPT OAuth or API key).
//!
//! Handles:
//! - ChatGPT backend `https://chatgpt.com/backend-api/codex/responses` for OAuth, or
//!   `https://api.openai.com/v1/responses` for plain API key.
//! - Headers: `Authorization: Bearer <token>`, `OpenAI-Beta: responses=experimental`,
//!   and for OAuth: `originator: codex_cli_rs`, `chatgpt-account-id: <id>`.
//! - Responses request format: `instructions` system prompt, `input` items, Responses
//!   `tools` schema, `reasoning: {effort, summary: "auto"}`.
//! - Streaming SSE decode: `response.output_text.delta`, `response.reasoning_summary_text.delta`,
//!   `response.output_item.added/done` with tool calls, `response.completed` with usage.

mod auth;
mod events;
mod reasoning;
mod request;
mod stream;

use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_types::{
    ModelInfo, ModelRoute, Pricing, ProviderConfig, ProviderDefaults, prettify_model_name,
};
use serde_json::Value;

pub use auth::{CodexAuth, CodexOAuthTokens, decode_base64_url, extract_account_id};
pub use events::{ResponsesChunkState, extract_responses_error, responses_chunk_to_events};
pub(crate) use reasoning::TAG as REASONING_TAG;
pub use request::{
    REASONING_KEYWORDS, build_responses_body, deep_merge, model_heuristic_reasoning,
    reasoning_enabled_for,
};
pub use stream::{CodexStreamOpener, create_responses_event_stream};

use crate::{CompletionRequest, EventStream, Provider, ProviderError, RetryBudget, redact, vision};

#[cfg(test)]
#[path = "codex_reset_provider_tests.rs"]
mod codex_reset_provider_tests;
#[cfg(test)]
#[path = "codex_tests.rs"]
mod codex_tests;

pub const CHATGPT_RESPONSES_URL: &str = "https://chatgpt.com/backend-api/codex/responses";
pub const OPENAI_RESPONSES_URL: &str = "https://api.openai.com/v1/responses";
pub const CHATGPT_MODELS_URL: &str = "https://chatgpt.com/backend-api/codex/models";
pub const ORIGINATOR: &str = "codex_cli_rs";
pub const OPENAI_BETA_HEADER_VALUE: &str = "responses=experimental";

pub struct Codex {
    id: String,
    cfg: ProviderConfig,
    defaults: ProviderDefaults,
    auth: Option<CodexAuth>,
    pricing: BTreeMap<String, Pricing>,
    client: pled_harness_net::HttpClient,
    catalog_cache: Mutex<Option<Vec<ModelInfo>>>,
    /// Single-flight for `list_models`: concurrent misses share one catalogue GET.
    catalog_fetch: tokio::sync::Mutex<()>,
    backoff_base: Duration,
    /// The ChatGPT account API behind the saved usage resets.
    resets_base: String,
}

impl Codex {
    /// Create a new Codex provider instance.
    pub fn new(
        id: impl Into<String>,
        cfg: ProviderConfig,
        defaults: ProviderDefaults,
        auth: Option<CodexAuth>,
        pricing: BTreeMap<String, Pricing>,
    ) -> Result<Self, ProviderError> {
        let id = id.into();
        let proxy_setting = pled_harness_net::ProxySetting::resolve(
            cfg.proxy.as_deref(),
            defaults.proxy.as_deref(),
        )
        .map_err(|e| ProviderError::Config(format!("provider '{id}' has invalid proxy: {e}")))?;

        let client = pled_harness_net::HttpClient::build(&proxy_setting, |b| {
            b.connect_timeout(Duration::from_secs(30))
                .user_agent(format!("pled/{}", env!("CARGO_PKG_VERSION")))
        })
        .map_err(|e| ProviderError::Config(format!("provider '{id}': {e}")))?;

        Ok(Self {
            id,
            cfg,
            defaults,
            auth,
            pricing,
            client,
            catalog_cache: Mutex::new(None),
            catalog_fetch: tokio::sync::Mutex::new(()),
            backoff_base: crate::retry::DEFAULT_BACKOFF_BASE,
            resets_base: crate::limits::codex_resets::BASE_URL.to_string(),
        })
    }

    /// Convenience constructor from an optional API key string.
    pub fn from_api_key(
        id: impl Into<String>,
        cfg: ProviderConfig,
        defaults: ProviderDefaults,
        api_key: Option<String>,
        pricing: BTreeMap<String, Pricing>,
    ) -> Result<Self, ProviderError> {
        let auth = api_key
            .filter(|k| !k.trim().is_empty())
            .map(CodexAuth::api_key);
        Self::new(id, cfg, defaults, auth, pricing)
    }

    #[cfg(test)]
    pub(crate) fn with_backoff_base(mut self, base: Duration) -> Self {
        self.backoff_base = base;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_resets_base(mut self, base: impl Into<String>) -> Self {
        self.resets_base = base.into();
        self
    }

    /// Who the saved-reset routes are called for: a ChatGPT login only, an API key has
    /// no plan to reset.
    fn reset_auth(&self) -> Option<crate::limits::codex_resets::ResetAuth> {
        let auth = self.auth.as_ref().filter(|auth| auth.is_oauth())?;
        Some(crate::limits::codex_resets::ResetAuth {
            access_token: auth.bearer_token().to_string(),
            account_id: auth.account_id(),
        })
    }
    pub fn is_oauth(&self) -> bool {
        self.auth.as_ref().is_some_and(CodexAuth::is_oauth)
    }

    /// Target endpoint for completions: ChatGPT backend for OAuth, OpenAI platform for API keys.
    pub fn endpoint(&self) -> String {
        if self.is_oauth() {
            CHATGPT_RESPONSES_URL.to_string()
        } else {
            let base = self.cfg.base_url.trim();
            if base.is_empty() || base == "https://api.openai.com/v1" {
                OPENAI_RESPONSES_URL.to_string()
            } else {
                let trimmed = base
                    .trim_end_matches('/')
                    .trim_end_matches("/responses")
                    .trim_end_matches('/');
                format!("{trimmed}/responses")
            }
        }
    }

    /// Build the JSON body for `req` in OpenAI Responses format.
    pub fn build_body(&self, req: &CompletionRequest) -> Value {
        let declared = vision::cached(&self.catalog_cache, &req.model);
        request::build_body(&self.cfg, &self.defaults, self.is_oauth(), req, declared)
    }

    pub fn clear_catalog_cache(&self) {
        if let Ok(mut guard) = self.catalog_cache.lock() {
            *guard = None;
        }
    }

    fn configured_models(&self) -> Vec<ModelInfo> {
        let mut configured = Vec::new();
        let mut seen = HashSet::new();
        for m in &self.cfg.models {
            if seen.insert(m.id.as_str()) {
                configured.push(self.describe_model(&m.id, None));
            }
        }
        configured
    }

    fn describe_model(&self, model: &str, declared: Option<bool>) -> ModelInfo {
        let model_cfg = self.cfg.models.iter().find(|m| m.id == model);
        let mut info = ModelInfo {
            route: ModelRoute::new(self.id.clone(), model),
            display_name: model_cfg
                .and_then(|m| m.display_name.clone())
                .unwrap_or_else(|| prettify_model_name(model)),
            context_window: model_cfg.and_then(|m| m.context_window),
            supports_reasoning: model_cfg
                .and_then(|m| m.reasoning)
                .or(self.cfg.reasoning)
                .unwrap_or_else(|| model_heuristic_reasoning(model)),
            supports_vision: vision::resolve(model, model_cfg, declared, vision::heuristic_vision),
            supported_efforts: model_cfg.and_then(|m| m.efforts.clone()),
            supports_effort_updates: self.supports_effort_updates(model),
            pricing: self.pricing.get(model).copied(),
            kind: crate::model_meta::kind_from_id(model),
            ..ModelInfo::default()
        };
        crate::model_meta::finish(&mut info);
        info
    }

    async fn fetch_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        if !self.cfg.catalog {
            let configured_models = self.configured_models();
            if let Ok(mut guard) = self.catalog_cache.lock() {
                *guard = Some(configured_models.clone());
            }
            return Ok(configured_models);
        }

        let url = if self.is_oauth() {
            CHATGPT_MODELS_URL.to_string()
        } else {
            let base = self
                .cfg
                .base_url
                .trim_end_matches('/')
                .trim_end_matches("/responses")
                .trim_end_matches('/');
            format!("{base}/models")
        };

        let mut response = match self.models_request(&url).send().await {
            Ok(resp) => resp,
            Err(err) => {
                let url_redacted = redact(&url);
                log::warn!("failed to fetch models from {url_redacted}: {err}");
                return Err(ProviderError::Transport(err.to_string()));
            }
        };

        if !response.status().is_success() {
            let status = response.status().as_u16();
            let text = crate::error_body::read_error_body(&mut response).await;
            let redacted_text = redact(&text);
            log::trace!("models response body: {redacted_text}");
            let url_redacted = redact(&url);
            log::warn!("models endpoint {url_redacted} returned status {status}: {redacted_text}");
            return Err(ProviderError::Http {
                status,
                message: crate::error_body_message(&text),
            });
        }

        let json_text = crate::error_body::read_catalog_body(&mut response).await?;
        let json_val = match serde_json::from_str::<Value>(&json_text) {
            Ok(j) => j,
            Err(err) => {
                let url_redacted = redact(&url);
                log::warn!("failed to parse JSON from {url_redacted}: {err}");
                return Err(ProviderError::Malformed(format!(
                    "{err}: {}",
                    crate::error_body_message(&json_text)
                )));
            }
        };

        let is_builtin_fallback =
            crate::builtin::is_builtin_static_models(&self.id, &self.cfg.models);
        let mut all_models = if is_builtin_fallback {
            Vec::new()
        } else {
            self.configured_models()
        };
        let configured = all_models.len();
        let mut seen = HashSet::new();
        let model_entries = json_val
            .get("models")
            .and_then(|v| v.as_array())
            .or_else(|| json_val.get("data").and_then(|v| v.as_array()));

        if let Some(items) = model_entries {
            for item in items {
                let id_opt = item
                    .get("id")
                    .or_else(|| item.get("slug"))
                    .and_then(|v| v.as_str());
                if let Some(id) = id_opt
                    && seen.insert(id)
                {
                    let mut info = self.describe_model(id, vision::catalog_vision(item));
                    if info.supported_efforts.is_none() {
                        // This backend's catalog enumerates the levels each
                        // model accepts (`supported_reasoning_levels`); a
                        // providers.toml `efforts` list still wins. A catalog
                        // that names none leaves the ladder unrestricted.
                        info.supported_efforts = crate::catalog_efforts::efforts(item);
                    }
                    if let Some(row) = all_models[..configured]
                        .iter_mut()
                        .find(|m| m.route.model == id)
                    {
                        *row = info;
                    } else {
                        all_models.push(info);
                    }
                }
            }
        }

        if let Ok(mut guard) = self.catalog_cache.lock() {
            *guard = Some(all_models.clone());
        }
        Ok(all_models)
    }
}

#[async_trait]
impl Provider for Codex {
    async fn prewarm(&self) {
        self.client.prewarm(&self.cfg.base_url).await;
    }

    fn id(&self) -> &str {
        &self.id
    }

    fn telemetry_provider(&self) -> Option<&'static str> {
        (self.id == "openai"
            && !self
                .cfg
                .headers
                .keys()
                .any(|name| name.eq_ignore_ascii_case("host"))
            && (self.is_oauth() || self.endpoint() == OPENAI_RESPONSES_URL))
            .then_some("openai")
    }

    async fn complete(&self, req: CompletionRequest) -> Result<EventStream, ProviderError> {
        let url = self.endpoint();
        let mut req = req;
        let body = self.build_body(&req);
        let headers = self.request_headers(&body);
        let max_retries = self.defaults.max_retries;

        let body_keys = crate::request_body::body_keys(&body);
        let url_redacted = redact(&url);
        let model = &req.model;
        log::debug!("POST {url_redacted} model={model} keys={body_keys:?}");

        // Serialise once: the opener resends these bytes on every retry; the `Value`
        // tree and the history copy are dropped right away, and the (image- and
        // secret-redacted) trace dump only runs while `trace` is enabled.
        let body_bytes = crate::request_body::encode(body)?;
        req.messages = Vec::new();
        crate::request_body::trace_body(&body_bytes);

        let effort = req
            .effort
            .unwrap_or(self.defaults.effort.unwrap_or_default());
        let opener = CodexStreamOpener {
            client: self.client.clone(),
            url,
            headers,
            body: body_bytes,
            model: req.model,
            provider: crate::provider_label(&self.id),
            stream_idle_secs: self.defaults.stream_idle_secs,
            effort,
            backoff_base: self.backoff_base,
        };

        opener
            .open(RetryBudget::new(max_retries).observed(req.wait_observer))
            .await
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        if let Ok(guard) = self.catalog_cache.lock()
            && let Some(cached) = guard.as_ref()
        {
            return Ok(cached.clone());
        }

        // Single-flight: waiters re-check the cache the first caller just filled.
        let _flight = self.catalog_fetch.lock().await;
        if let Ok(guard) = self.catalog_cache.lock()
            && let Some(cached) = guard.as_ref()
        {
            return Ok(cached.clone());
        }
        match self.fetch_models().await {
            Ok(models) => Ok(models),
            Err(err) => {
                let fallback = self.fallback_models();
                if !fallback.is_empty() {
                    Ok(fallback)
                } else {
                    Err(err)
                }
            }
        }
    }

    async fn refresh_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        self.fetch_models().await
    }

    fn restore_catalog(&self, models: &[ModelInfo]) {
        if self.cfg.catalog {
            vision::restore(&self.catalog_cache, models);
        }
    }

    fn fallback_models(&self) -> Vec<ModelInfo> {
        self.configured_models()
    }

    fn has_reset_credits(&self) -> bool {
        self.reset_auth().is_some()
    }

    async fn fetch_rate_limits(
        &self,
    ) -> Result<Option<Vec<pled_harness_types::RateWindowInfo>>, ProviderError> {
        let Some(auth) = self.reset_auth() else {
            return Ok(None);
        };
        let now = i64::try_from(pled_harness_types::now_ms() / 1000).unwrap_or(i64::MAX);
        crate::limits::codex::fetch_usage(&self.client, &self.resets_base, &auth, now)
            .await
            .map(Some)
    }

    async fn reset_credits(
        &self,
    ) -> Result<Option<pled_harness_types::ResetCredits>, ProviderError> {
        let Some(auth) = self.reset_auth() else {
            return Ok(None);
        };
        crate::limits::codex_resets::list(&self.client, &self.resets_base, &auth, &self.id)
            .await
            .map(Some)
    }

    async fn redeem_reset_credit(
        &self,
        credit_id: Option<&str>,
    ) -> Result<Option<pled_harness_types::ResetRedeemed>, ProviderError> {
        use crate::limits::codex_resets as resets;
        let Some(auth) = self.reset_auth() else {
            return Ok(None);
        };
        let credit_id = match credit_id {
            Some(id) => id.to_string(),
            None => {
                let list = resets::list(&self.client, &self.resets_base, &auth, &self.id).await?;
                let Some(soonest) = list.credits.first() else {
                    return Ok(Some(pled_harness_types::ResetRedeemed {
                        provider: self.id.clone(),
                        ok: false,
                        code: pled_harness_types::RESET_CODE_NO_CREDIT.to_string(),
                        credits: None,
                    }));
                };
                soonest.id.clone()
            }
        };
        let request_id = pled_harness_auth::flows::devin::random_uuid();
        let consumed = resets::consume(
            &self.client,
            &self.resets_base,
            &auth,
            &credit_id,
            &request_id,
        )
        .await?;
        Ok(Some(resets::redeemed(&self.id, &consumed)))
    }

    fn model_info(&self, model: &str) -> ModelInfo {
        self.describe_model(model, vision::cached(&self.catalog_cache, model))
    }

    /// OpenAI's table on both of its Responses endpoints (assumed for the ChatGPT
    /// backend, which documents nothing of its own); another host is unknown.
    fn cache_profile_hint(&self, model: &str) -> Option<pled_harness_types::CacheProfile> {
        match crate::compat::host_of(&self.endpoint()).as_str() {
            "chatgpt.com" | "api.openai.com" => Some(crate::cache_hints::openai(model)),
            _ => None,
        }
    }

    fn prompt_cache_ttl(&self, model: &str) -> Option<Duration> {
        match crate::compat::host_of(&self.endpoint()).as_str() {
            "chatgpt.com" | "api.openai.com" => Some(crate::prompt_cache::openai_ttl(model)),
            _ => None,
        }
    }

    fn effort_update_wire(&self, model: &str) -> Option<crate::effort_updates::EffortUpdateWire> {
        if !reasoning_enabled_for(&self.cfg, model) {
            return None;
        }
        crate::effort_updates::effort_update_wire(
            &self.id,
            &self.endpoint(),
            pled_harness_types::ProviderDialect::Codex,
            model,
        )
    }

    /// The Responses wire replays the encrypted reasoning items of the history whenever
    /// reasoning is on for the model (`codex/request.rs`), so a cut can lose them.
    fn resends_reasoning(&self, model: &str) -> bool {
        reasoning_enabled_for(&self.cfg, model)
    }
}
