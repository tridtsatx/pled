//! Anthropic Messages API provider transport.
//!
//! Features:
//! - POST {base_url}/messages with `anthropic-version: 2023-06-01`, streaming SSE.
//! - API-key auth only (`x-api-key` header); the key is sent as given and the API judges it.
//! - Adaptive thinking + `output_config.effort` on Claude 4.6 and newer, a thinking budget
//!   before that; prompt-cache breakpoints on the static system block and the last message.
//! - Anthropic SSE event decoding (message_start, content_block_start/delta/stop, message_delta, ping, error)
//! - Model catalog fetching (`GET /models`) and caching.

mod breakpoints;
pub mod request;
pub mod retry;
pub mod stream;
pub mod types;

use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_types::{
    ModelInfo, ModelRoute, Pricing, ProviderConfig, ProviderDefaults, prettify_model_name,
};
use serde_json::Value;

pub use types::DEFAULT_MAX_OUTPUT_TOKENS;

use self::retry::AnthropicStreamOpener;
use crate::{CompletionRequest, EventStream, Provider, ProviderError, RetryBudget, redact, vision};

#[cfg(test)]
#[path = "breakpoints_tests.rs"]
mod breakpoints_tests;

#[cfg(test)]
#[path = "../anthropic_tests.rs"]
mod anthropic_tests;

pub struct Anthropic {
    id: String,
    cfg: ProviderConfig,
    defaults: ProviderDefaults,
    api_key: Option<String>,
    pricing: BTreeMap<String, Pricing>,
    client: pled_harness_net::HttpClient,
    catalog_cache: Mutex<Option<Vec<ModelInfo>>>,
    backoff_base: Duration,
}

impl Anthropic {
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

        let client = pled_harness_net::HttpClient::build(&proxy_setting, |b| {
            b.connect_timeout(Duration::from_secs(30))
        })
        .map_err(|e| ProviderError::Config(format!("provider '{id}': {e}")))?;

        Ok(Self {
            id,
            cfg,
            defaults,
            api_key,
            pricing,
            client,
            catalog_cache: Mutex::new(None),
            backoff_base: crate::retry::DEFAULT_BACKOFF_BASE,
        })
    }

    #[cfg(test)]
    pub(crate) fn with_backoff_base(mut self, base: Duration) -> Self {
        self.backoff_base = base;
        self
    }

    pub fn api_key(&self) -> Option<&str> {
        self.api_key.as_deref()
    }

    pub fn build_url(&self) -> String {
        let base = self.cfg.base_url.trim_end_matches('/');
        if base.ends_with("/messages") {
            base.to_string()
        } else {
            format!("{base}/messages")
        }
    }

    pub fn build_headers(&self) -> Vec<(String, String)> {
        let mut headers = Vec::new();
        headers.push((
            "anthropic-version".to_string(),
            types::ANTHROPIC_VERSION.to_string(),
        ));
        headers.push(("content-type".to_string(), "application/json".to_string()));
        headers.push(("accept".to_string(), "text/event-stream".to_string()));

        headers.push((
            "User-Agent".to_string(),
            format!("pled/{}", env!("CARGO_PKG_VERSION")),
        ));
        if let Some(key) = &self.api_key {
            headers.push(("x-api-key".to_string(), key.clone()));
        }

        for (k, v) in &self.cfg.headers {
            headers.push((k.clone(), v.clone()));
        }

        headers
    }

    pub fn build_headers_for(&self, req: &CompletionRequest) -> Vec<(String, String)> {
        let mut headers = self.build_headers();
        if request::uses_live_effort_updates(
            &self.id,
            &self.cfg.base_url,
            req,
            self.reasoning_enabled_for(&req.model),
        ) {
            let beta = crate::effort_updates::MID_CONVERSATION_OUTPUT_CONFIG_BETA;
            if let Some((_, val)) = headers
                .iter_mut()
                .find(|(k, _)| k.eq_ignore_ascii_case("anthropic-beta"))
            {
                let already_present = val.split(',').any(|part| part.trim() == beta);
                if !already_present {
                    if val.trim().is_empty() {
                        *val = beta.to_string();
                    } else {
                        val.push(',');
                        val.push_str(beta);
                    }
                }
            } else {
                headers.push(("anthropic-beta".to_string(), beta.to_string()));
            }
        }
        headers
    }

    pub fn build_body(&self, req: &CompletionRequest) -> Value {
        let pin = self.cfg.models.iter().find(|m| m.id == req.model);
        let declared = vision::cached(&self.catalog_cache, &req.model);
        request::build_body_for(
            &self.id,
            &self.cfg.base_url,
            req,
            self.reasoning_enabled_for(&req.model),
            self.defaults.effort.unwrap_or_default(),
            vision::resolve(&req.model, pin, declared, types::model_supports_vision),
            self.cfg.extra_body.as_ref(),
        )
    }

    fn reasoning_enabled_for(&self, model: &str) -> bool {
        let model_cfg = self.cfg.models.iter().find(|m| m.id == model);
        if let Some(cfg) = model_cfg
            && let Some(r) = cfg.reasoning
        {
            return r;
        }
        if let Some(r) = self.cfg.reasoning {
            return r;
        }
        types::model_heuristic_reasoning(model)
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

    /// A `/models` row as a [`ModelInfo`]: the row's own facts (name, context window,
    /// output cap, image input) fill what no `[[providers.<id>.models]]` pin states.
    fn catalog_model_info(&self, id: &str, item: &Value) -> ModelInfo {
        let declared = item
            .pointer("/capabilities/image_input/supported")
            .and_then(Value::as_bool)
            .or_else(|| vision::catalog_vision(item));
        let mut info = self.describe_model(id, declared);
        let pinned = self.cfg.models.iter().find(|m| m.id == id);
        if pinned.and_then(|m| m.display_name.as_ref()).is_none()
            && let Some(name) = item.get("display_name").and_then(Value::as_str)
            && !name.trim().is_empty()
        {
            info.display_name = name.to_string();
        }
        let limit = |key: &str| {
            item.get(key)
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .filter(|&n| n > 0)
        };
        if info.context_window.is_none() {
            info.context_window = limit("max_input_tokens");
        }
        info.max_output = limit("max_tokens");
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

        // One page of up to 1000 rows (the API default is 20, which cuts the list short).
        let url = format!(
            "{}/models?limit=1000",
            self.cfg.base_url.trim_end_matches('/')
        );
        let mut req_builder = self.client.get(&url);
        req_builder = req_builder.header("anthropic-version", types::ANTHROPIC_VERSION);

        req_builder =
            req_builder.header("User-Agent", format!("pled/{}", env!("CARGO_PKG_VERSION")));
        if let Some(key) = &self.api_key {
            req_builder = req_builder.header("x-api-key", key);
        }

        for (k, v) in &self.cfg.headers {
            req_builder = req_builder.header(k, v);
        }

        let mut response = match req_builder.send().await {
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
        if log::log_enabled!(log::Level::Trace) {
            let redacted_json = redact(&json_text);
            log::trace!("models response body: {redacted_json}");
        }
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
        if let Some(data) = json_val.get("data").and_then(|v| v.as_array()) {
            for item in data {
                if let Some(id) = item.get("id").and_then(|v| v.as_str())
                    && seen.insert(id)
                {
                    let info = self.catalog_model_info(id, item);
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
impl Provider for Anthropic {
    async fn prewarm(&self) {
        self.client.prewarm(&self.cfg.base_url).await;
    }

    fn id(&self) -> &str {
        &self.id
    }

    fn telemetry_provider(&self) -> Option<&'static str> {
        crate::builtin::telemetry_provider(&self.id, &self.cfg)
    }

    fn cache_profile_hint(&self, model: &str) -> Option<pled_harness_types::CacheProfile> {
        Some(crate::cache_hints::anthropic(model))
    }

    /// The breakpoints this wire sets ask for the default lifetime (no `ttl`).
    fn prompt_cache_ttl(&self, _model: &str) -> Option<std::time::Duration> {
        Some(crate::prompt_cache::ANTHROPIC_TTL)
    }

    /// Thinking blocks go back with their signatures (`request.rs`).
    fn resends_reasoning(&self, _model: &str) -> bool {
        true
    }

    fn effort_update_wire(&self, model: &str) -> Option<crate::effort_updates::EffortUpdateWire> {
        if !self.reasoning_enabled_for(model)
            || types::model_thinking_wire(model) != types::ThinkingWire::Adaptive
        {
            return None;
        }
        let wire = crate::effort_updates::effort_update_wire(
            &self.id,
            &self.cfg.base_url,
            pled_harness_types::ProviderDialect::Anthropic,
            model,
        );
        (wire == Some(crate::effort_updates::EffortUpdateWire::AnthropicOutputConfig))
            .then_some(crate::effort_updates::EffortUpdateWire::AnthropicOutputConfig)
    }

    async fn complete(&self, req: CompletionRequest) -> Result<EventStream, ProviderError> {
        let url = self.build_url();
        let headers = self.build_headers_for(&req);
        let body = self.build_body(&req);
        let max_retries = self.defaults.max_retries;

        let body_keys: Vec<&str> = body
            .as_object()
            .map(|obj| obj.keys().map(String::as_str).collect())
            .unwrap_or_default();
        let url_redacted = redact(&url);
        let model = &req.model;
        log::debug!("POST {url_redacted} model={model} keys={body_keys:?}");

        // Serialize once: the opener resends these bytes on every retry, and
        // the trace dump reuses them — the `Value` DOM dies with this fn and
        // the redact copy only exists while `trace` is enabled.
        let body_bytes = bytes::Bytes::from(serde_json::to_vec(&body).unwrap_or_default());
        if log::log_enabled!(log::Level::Trace) {
            let body_text = String::from_utf8_lossy(&body_bytes);
            let body_redacted = redact(&body_text);
            log::trace!("request body: {body_redacted}");
        }
        drop(body);

        let effort = req
            .effort
            .unwrap_or(self.defaults.effort.unwrap_or_default());
        let opener = AnthropicStreamOpener {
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

    fn model_info(&self, model: &str) -> ModelInfo {
        self.describe_model(model, vision::cached(&self.catalog_cache, model))
    }
}

impl Anthropic {
    fn describe_model(&self, model: &str, declared: Option<bool>) -> ModelInfo {
        let model_cfg = self.cfg.models.iter().find(|m| m.id == model);

        let display_name = model_cfg
            .and_then(|m| m.display_name.clone())
            .unwrap_or_else(|| prettify_model_name(model));

        // A per-model pin only; the registry resolves the rest
        // (`ProviderRegistry::context_window`).
        let context_window = model_cfg.and_then(|m| m.context_window);

        let supports_reasoning = model_cfg
            .and_then(|m| m.reasoning)
            .or(self.cfg.reasoning)
            .unwrap_or_else(|| types::model_heuristic_reasoning(model));

        let pricing = self.pricing.get(model).copied();

        let mut info = ModelInfo {
            route: ModelRoute::new(self.id.clone(), model),
            display_name,
            context_window,
            supports_reasoning,
            supports_vision: vision::resolve(
                model,
                model_cfg,
                declared,
                types::model_supports_vision,
            ),
            supported_efforts: model_cfg.and_then(|m| m.efforts.clone()),
            supports_effort_updates: self.supports_effort_updates(model),
            pricing,
            kind: crate::model_meta::kind_from_id(model),
            ..ModelInfo::default()
        };
        crate::model_meta::finish(&mut info);
        info
    }
}
