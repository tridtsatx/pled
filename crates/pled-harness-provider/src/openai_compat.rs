//! OpenAI-compatible `/chat/completions` adapter (spec §11).
//!
//! Request body: `model`, `messages` (system = static + "\n\n" + dynamic as the first
//! `system` message; assistant messages carry `tool_calls`; `Role::Tool` messages
//! become `{"role":"tool","tool_call_id":..,"content":..}`; [`reasoning`] selects
//! same-route thinking), `tools` as `{"type":"function","function":{name,description,parameters}}`,
//! `tool_choice: "auto"` when tools are present, `stream: true`,
//! `stream_options: {"include_usage": true}`, `reasoning_effort` when reasoning is
//! enabled for the model (config `reasoning`, model config, or `None` = auto: send for
//! models whose id suggests reasoning support — keep the heuristic small), effort
//! sent as the chosen level (`low` … `max`, see `Compat::effort_str`) unless
//! `effort_map` overrides, and `extra_body` merged last. A 400 that rejects the
//! level is retried once a rung lower (`effort_fallback`).
//!
//! Images: a user message with images becomes a `content` array of
//! `{"type":"text"}` and `{"type":"image_url","image_url":{"url":"data:<mime>;base64,..."}}`
//! parts (bytes are loaded lazily from the image store). Chat completions cannot carry
//! images inside `tool` messages, so images returned by tools are sent as one `user`
//! follow-up message placed right after the whole run of `tool` messages (never between
//! them: every `tool_call_id` must be answered contiguously). Models without vision (or a
//! provider set to `image_transport = "text_only"`) get text placeholders instead.
//!
//! SSE parsing is tolerant: `delta.content`, `delta.reasoning_content` or
//! `delta.reasoning` or `delta.thinking` (string), `delta.tool_calls[i]` with `index`
//! (missing index = position in array), `finish_reason` (`stop` → EndTurn,
//! `tool_calls` → ToolUse, `length` → MaxTokens, `content_filter` → ContentFilter),
//! `usage` (`prompt_tokens`, `completion_tokens`, `completion_tokens_details.reasoning_tokens`,
//! `prompt_tokens_details.cached_tokens`), `[DONE]`. Unknown fields ignored. An
//! `error` object in the stream or a non-2xx status becomes `ProviderError`.
//!
//! Retries (see `retry.rs`): connection/429/5xx retried with backoff 1 s → 30 s (jitter),
//! up to `max_retries`. A retryable error arriving *inside* the stream (gateways report
//! upstream 429/5xx as an `error` object in an HTTP 200 body) reopens the request as long
//! as the turn has not emitted any output yet. A stream idle longer than
//! `stream_idle_secs × effort factor` ends with `ProviderError::IdleTimeout`.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_types::{
    ModelInfo, ModelKind, ModelRoute, Pricing, ProviderConfig, ProviderDefaults,
    prettify_model_name,
};
use serde_json::Value;

use crate::compat::Compat;
use crate::reference::ReferenceCatalog;
pub use crate::sse::{ChunkState, SseParser, chunk_to_events};
use crate::{CompletionRequest, EventStream, Provider, ProviderError, RetryBudget};

mod catalog;
mod redaction;
mod request;

pub use catalog::model_supports_vision;
#[cfg(test)]
pub(crate) use redaction::REDACT_CALLS;
pub use redaction::redact;
pub(crate) use request::load_image_payload;

#[cfg(test)]
#[path = "openai_compat_tests.rs"]
mod openai_compat_tests;

#[path = "compat_reasoning.rs"]
mod reasoning;

/// Connect timeout when neither the provider entry nor `[provider]` names one.
const DEFAULT_CONNECT_SECS: u64 = 30;

pub struct OpenAiCompat {
    id: String,
    cfg: ProviderConfig,
    /// Wire quirks of the endpoint behind `cfg.base_url`.
    compat: Compat,
    defaults: ProviderDefaults,
    api_key: Option<String>,
    pricing: BTreeMap<String, Pricing>,
    client: pled_harness_net::HttpClient,
    catalog_cache: Mutex<Option<Vec<ModelInfo>>>,
    /// models.dev reference the registry enriches the picker rows from; `None` outside a registry.
    reference: Option<Arc<ReferenceCatalog>>,
    zdr_only: Option<Arc<AtomicBool>>,
    /// Single-flight for `list_models`: concurrent misses share one catalogue GET.
    catalog_fetch: tokio::sync::Mutex<()>,
    /// First retry backoff step; only tuned down by tests.
    backoff_base: Duration,
    /// Levels models accepted after rejecting a higher one.
    effort_ceilings: crate::effort_fallback::EffortCeilings,
}

impl OpenAiCompat {
    /// `api_key` is already resolved by `pled-harness-config`.
    pub fn new(
        id: impl Into<String>,
        cfg: ProviderConfig,
        defaults: ProviderDefaults,
        api_key: Option<String>,
        pricing: BTreeMap<String, Pricing>,
    ) -> Result<Self, ProviderError> {
        let id = id.into();
        if cfg.base_url.trim().is_empty() {
            return Err(ProviderError::Config(format!(
                "provider '{id}' has empty base_url"
            )));
        }

        let proxy_setting = pled_harness_net::ProxySetting::resolve(
            cfg.proxy.as_deref(),
            defaults.proxy.as_deref(),
        )
        .map_err(|e| ProviderError::Config(format!("provider '{id}' has invalid proxy: {e}")))?;

        // Per-provider timeouts win over the global `[provider]` defaults; an
        // entry that sets none is bounded exactly as before.
        let connect = Duration::from_secs(cfg.timeouts.connect_secs_or(DEFAULT_CONNECT_SECS));
        let client = pled_harness_net::HttpClient::build(&proxy_setting, move |b| {
            b.connect_timeout(connect)
                .user_agent(format!("pled/{}", env!("CARGO_PKG_VERSION")))
        })
        .map_err(|e| ProviderError::Config(format!("provider '{id}': {e}")))?;

        let compat = Compat::for_base_url(&cfg.base_url);

        Ok(Self {
            id,
            cfg,
            compat,
            defaults,
            api_key,
            pricing,
            client,
            catalog_cache: Mutex::new(None),
            reference: None,
            zdr_only: None,
            catalog_fetch: tokio::sync::Mutex::new(()),
            backoff_base: crate::retry::DEFAULT_BACKOFF_BASE,
            effort_ceilings: Default::default(),
        })
    }

    /// Consult `reference` for image input the catalogue and the id leave unknown, the
    /// way the registry fills the picker row (`reference::enrich`).
    pub fn with_reference(mut self, reference: Arc<ReferenceCatalog>) -> Self {
        self.reference = Some(reference);
        self
    }

    pub(crate) fn with_zdr_only(mut self, strict: Arc<AtomicBool>) -> Self {
        self.zdr_only = Some(strict);
        self
    }

    /// Shorten the retry backoff schedule (tests drive real retries without real waits).
    #[cfg(test)]
    pub(crate) fn with_backoff_base(mut self, base: Duration) -> Self {
        self.backoff_base = base;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_compat(mut self, compat: Compat) -> Self {
        self.compat = compat;
        self
    }

    pub(crate) fn with_opencode_headers(mut self) -> Self {
        self.compat.opencode_headers = true;
        self
    }

    /// Send `body` for `req` with the transport retries; `req` stays the caller's.
    async fn open_body(
        &self,
        req: &CompletionRequest,
        body: Value,
    ) -> Result<EventStream, ProviderError> {
        // `path` is the deployment half of the endpoint: a fixed suffix, or a
        // template whose `{model}` placeholder routes per model. Absent, the
        // dialect's own default applies.
        let url = self
            .cfg
            .completion_url(self.cfg.effective_dialect(), &req.model);
        let max_retries = self.cfg.timeouts.max_retries_or(self.defaults.max_retries);

        let body_keys = crate::request_body::body_keys(&body);
        let url_redacted = redact(&url);
        let model = &req.model;
        log::debug!("POST {url_redacted} model={model} keys={body_keys:?}");

        // Serialise once: the opener resends these bytes on every retry; the `Value`
        // tree is dropped right away, and the (image- and secret-redacted) trace
        // dump only runs while `trace` is enabled. The caller keeps the history
        // refs (refcount bumps) only until this returns, for an effort step-down.
        let body_bytes = crate::request_body::encode(body)?;
        crate::request_body::trace_body(&body_bytes);

        let effort = req
            .effort
            .unwrap_or(self.defaults.effort.unwrap_or_default());
        let opener = crate::retry::StreamOpener {
            client: self.client.clone(),
            url,
            api_key: self.api_key.clone(),
            headers: self.request_headers(req.cache_key.as_deref()),
            body: body_bytes,
            model: req.model.clone(),
            provider: crate::provider_label(&self.id),
            stream_idle_secs: self
                .cfg
                .timeouts
                .stream_idle_secs_or(self.defaults.stream_idle_secs),
            effort,
            backoff_base: self.backoff_base,
        };

        opener
            .open(RetryBudget::new(max_retries).observed(req.wait_observer.clone()))
            .await
    }
}

/// The effort value `body` carries, whichever field its wire uses.
fn sent_effort(body: &Value) -> Option<String> {
    body.get("reasoning_effort")
        .or_else(|| body.get("reasoning")?.get("effort"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

#[async_trait]
impl Provider for OpenAiCompat {
    async fn prewarm(&self) {
        self.client.prewarm(&self.cfg.base_url).await;
    }

    fn id(&self) -> &str {
        &self.id
    }

    fn telemetry_provider(&self) -> Option<&'static str> {
        let path = self.cfg.path.as_deref().map(str::trim).unwrap_or("");
        if !path.is_empty() && path != "/chat/completions" {
            return None;
        }
        crate::builtin::telemetry_provider(&self.id, &self.cfg)
    }

    async fn complete(&self, req: CompletionRequest) -> Result<EventStream, ProviderError> {
        let mut req = req;
        let mut effort = self.effort_ceilings.cap(
            &req.model,
            req.effort
                .unwrap_or(self.defaults.effort.unwrap_or_default()),
        );
        // A ladder this endpoint named earlier (or the model's known one) is
        // honoured before the request goes out, not after a 400.
        let learned = crate::learned_efforts::global().get(&self.id, &req.model);
        if let Some(ladder) = &learned {
            effort = effort.clamp_to(ladder).unwrap_or(effort);
        }
        req.effort = Some(effort);
        let body = self.build_body(&req);
        let sent = sent_effort(&body);
        let err = match self.open_body(&req, body).await {
            Ok(stream) => return Ok(stream),
            Err(err) => err,
        };
        // One retry when the endpoint rejected the level itself, never a loop.
        let Some((sent, lower, ladder)) = sent.and_then(|sent| {
            let ladder = crate::effort_fallback::accepted_levels(&err, &sent);
            let nearest = ladder
                .as_deref()
                .and_then(|levels| effort.clamp_to(levels))
                .filter(|level| *level != effort);
            let lower =
                nearest.or_else(|| crate::effort_fallback::step_down(&err, &sent, effort))?;
            Some((sent, lower, ladder))
        }) else {
            return Err(err);
        };
        req.effort = Some(lower);
        let body = self.build_body(&req);
        let Some(retried) = sent_effort(&body).filter(|s| *s != sent) else {
            // `extra_body` or `effort_map` pins the value: a lower level would
            // resend the rejected one.
            return Err(err);
        };
        let stream = self.open_body(&req, body).await?;
        self.effort_ceilings.remember(&req.model, lower);
        if let Some(ladder) = ladder {
            crate::learned_efforts::global().record(&self.id, &req.model, ladder);
        }
        let id = &self.id;
        req.wait_observer
            .notice(format!("{id} rejected effort `{sent}`; using `{retried}`"));
        Ok(stream)
    }

    async fn fetch_rate_limits(
        &self,
    ) -> Result<Option<Vec<pled_harness_types::RateWindowInfo>>, ProviderError> {
        let (c, id, url, key) = (
            &self.client,
            &self.id,
            &self.cfg.base_url,
            self.api_key.as_deref(),
        );
        crate::limits::fetch_rate_limits_if_supported(c, id, url, key).await
    }
    async fn fetch_balance(
        &self,
    ) -> Result<Option<pled_harness_types::usage_overview::ProviderBalanceInfo>, ProviderError>
    {
        let (c, id, url, key) = (
            &self.client,
            &self.id,
            &self.cfg.base_url,
            self.api_key.as_deref(),
        );
        crate::limits::fetch_balance_if_supported(c, id, url, key).await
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

    fn fallback_models(&self) -> Vec<ModelInfo> {
        self.configured_models()
    }

    fn model_info(&self, model: &str) -> ModelInfo {
        let model_cfg = self.cfg.models.iter().find(|m| m.id == model);

        let display_name = model_cfg
            .and_then(|m| m.display_name.clone())
            .unwrap_or_else(|| prettify_model_name(model));

        // Only a per-model pin: the provider-wide `context_window` is a
        // fallback the registry applies below `/models` and the reference
        // catalog (`ProviderRegistry::context_window`), not a fact about it.
        let context_window = model_cfg.and_then(|m| m.context_window);

        let supports_reasoning = model_cfg
            .and_then(|m| m.reasoning)
            .or(self.cfg.reasoning)
            .unwrap_or_else(|| self.compat.heuristic_reasoning(model));

        let pricing = self.pricing.get(model).copied();

        let kind = model_cfg
            .and_then(|m| m.kind)
            .unwrap_or_else(|| crate::model_meta::kind_from_id(model));
        let supports_audio = model_cfg
            .and_then(|m| m.audio)
            .unwrap_or_else(|| kind == ModelKind::Stt || self.audio_for(model));
        let supports_realtime_stt = self.is_openai_realtime_model(model);

        let mut info = ModelInfo {
            route: ModelRoute::new(self.id.clone(), model),
            display_name,
            context_window,
            supports_reasoning,
            supports_vision: self.vision_for(model),
            supports_audio,
            supports_realtime_stt,
            // providers.toml `efforts` wins. A `/models` entry that names its
            // own levels overrides nothing and fills the gap in `fetch_models`;
            // one that names none leaves the ladder unrestricted, because
            // OpenRouter's `supported_parameters` says which parameter exists,
            // not which values it takes.
            supported_efforts: model_cfg.and_then(|m| m.efforts.clone()).or_else(|| {
                supports_reasoning
                    .then(|| self.compat.model_ladder(model))
                    .flatten()
            }),
            supports_effort_updates: self.supports_effort_updates(model),
            pricing,
            kind,
            ..ModelInfo::default()
        };
        crate::model_meta::finish(&mut info);
        info
    }

    fn supports_stt(&self) -> bool {
        if self.id == "openrouter" {
            return true;
        }
        if let Some(builtin) = crate::builtin::find_builtin(&self.id) {
            if !builtin.stt_models.is_empty() {
                return true;
            }
            return self.cfg.models.iter().any(|m| {
                m.audio == Some(true) || crate::model_meta::kind_from_id(&m.id) == ModelKind::Stt
            });
        }
        // Custom (non-builtin) OpenAI-compatible endpoints (e.g. whisper.cpp, speaches, vLLM).
        true
    }

    fn supports_stt_stream(&self, model: &str) -> bool {
        self.is_openai_realtime_model(model)
    }

    async fn transcribe(&self, req: crate::SttRequest) -> Result<String, ProviderError> {
        let info = self.model_info(&req.model);
        if matches!(
            info.kind,
            ModelKind::Tts
                | ModelKind::Image
                | ModelKind::Video
                | ModelKind::Embedding
                | ModelKind::Rerank
        ) {
            return Err(ProviderError::Config(format!(
                "model '{}' on '{}' is a {} model and cannot transcribe speech",
                req.model,
                self.id,
                info.kind.as_str()
            )));
        }
        let lower = req.model.to_ascii_lowercase();
        let is_dashscope_host = matches!(
            crate::media::media_backend_for(&self.id, &self.cfg.base_url),
            Some(crate::media::MediaBackend::DashScope)
        );
        let is_qwen_audio_asr = lower.starts_with("qwen-audio") && lower.contains("asr");
        let is_dashscope_asr = lower.starts_with("qwen") && lower.contains("asr");
        let use_chat_audio = is_dashscope_asr || info.kind == ModelKind::Chat;
        let headers = self.request_headers(None);
        let label = crate::provider_label(&self.id);
        if is_dashscope_host && is_qwen_audio_asr {
            let root = crate::media::dashscope::dashscope_api_root(&self.cfg.base_url);
            let url = format!("{root}/api/v1/services/aigc/multimodal-generation/generation");
            crate::stt::openai::transcribe_dashscope_asr(
                &self.client,
                &url,
                self.api_key.as_deref(),
                &headers,
                &req,
                &label,
            )
            .await
        } else if use_chat_audio {
            let url = self
                .cfg
                .completion_url(self.cfg.effective_dialect(), &req.model);
            crate::stt::openai::transcribe_chat_audio(
                &self.client,
                &url,
                self.api_key.as_deref(),
                &headers,
                &req,
                &label,
            )
            .await
        } else {
            let url = self.cfg.stt_url_for(self.cfg.effective_dialect());
            crate::stt::openai::transcribe_multipart(
                &self.client,
                &url,
                self.api_key.as_deref(),
                &headers,
                &req,
                &label,
            )
            .await
        }
    }

    async fn start_stt_stream(
        &self,
        req: crate::SttRequest,
    ) -> Result<crate::SttSession, ProviderError> {
        if !self.is_openai_realtime_model(&req.model) {
            return Err(ProviderError::Config(format!(
                "model '{}' on '{}' does not support real-time streaming STT",
                req.model, self.id
            )));
        }
        crate::stt::openai_realtime::start_stream(&self.cfg.base_url, self.api_key.as_deref(), &req)
            .await
    }

    fn supports_media(&self, _kind: pled_harness_types::media::MediaKind) -> bool {
        crate::media::media_backend_for(&self.id, &self.cfg.base_url).is_some()
    }
    async fn generate_media(
        &self,
        req: crate::media::MediaGenRequest,
    ) -> Result<pled_harness_types::media::MediaGenResult, ProviderError> {
        let headers = self.request_headers(None);
        crate::media::generate_for_provider(
            &self.id,
            &self.cfg.base_url,
            self.api_key.as_deref(),
            &headers,
            &self.client,
            req,
        )
        .await
    }
    fn cache_profile_hint(&self, model: &str) -> Option<pled_harness_types::CacheProfile> {
        crate::cache_hints::compat(&self.cfg.base_url, model)
    }

    fn resends_reasoning(&self, model: &str) -> bool {
        let cfg = self.cfg.models.iter().find(|m| m.id == model);
        self.replay_for(model, cfg, cfg.is_none_or(|m| m.tools_or(true)))
            .is_some()
    }

    fn effort_update_wire(&self, model: &str) -> Option<crate::effort_updates::EffortUpdateWire> {
        let wire = crate::effort_updates::effort_update_wire(
            &self.id,
            &self.cfg.base_url,
            self.cfg.effective_dialect(),
            model,
        )?;
        let model_cfg = self.cfg.models.iter().find(|m| m.id == model);
        // Every model in the OpenRouter effort-update allowlist is a reasoning model;
        // respect explicit `reasoning = false` or `thinking_mode = never`.
        let reasoning_on = model_cfg
            .and_then(|m| m.reasoning)
            .or(self.cfg.reasoning)
            .unwrap_or(true);
        if !self.cfg.compat.sends_thinking_for(reasoning_on) {
            return None;
        }
        Some(wire)
    }

    fn prompt_cache_ttl(&self, model: &str) -> Option<Duration> {
        crate::prompt_cache::openai_compat_ttl(&crate::compat::host_of(&self.cfg.base_url), model)
    }
}
