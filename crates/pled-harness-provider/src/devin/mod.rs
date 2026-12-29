//! Devin (devin.ai / Cognition) transport over Connect-RPC with protobuf codec.
//!
//! Protocol flow:
//! 1. `list_models`: calls `/exa.api_server_pb.ApiServerService/GetCliModelConfigs`
//!    encoded as `{1 metadata}` and returns repeated model configurations. Merges
//!    returned models with statically configured ones.
//! 2. `complete`: calls `/exa.api_server_pb.ApiServerService/GetChatMessage` server stream
//!    directly (model selected in request field 21). Decodes protobuf frames and detects
//!    inline tool calls within `delta_text`.
//! 3. Retries and idle timeouts reuse the crate's backoff and timeout machinery.

pub mod catalog;
pub mod connect;
mod connect_error;
pub mod proto;
pub mod stream;
pub mod tool_parser;
pub mod wire;

use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_types::{
    Effort, ModelInfo, ModelRoute, Pricing, ProviderConfig, ProviderDefaults, Role,
    prettify_model_name,
};

pub use catalog::{Family, fold_families, parse_model_id};
pub use connect::{
    CONNECT_FLAG_END_STREAM, ConnectClient, ConnectFrameDecoder, DecodedFrame, encode_connect_frame,
};
pub use proto::{ProtoError, Reader, WireType, WireValue, Writer, decode_varint, encode_varint};
pub use stream::{DevinStreamOpener, create_devin_event_stream};
pub use tool_parser::{InlineToolCallParser, find_json_object_end};
pub use wire::*;

use crate::{CompletionRequest, EventStream, Provider, ProviderError, RetryBudget, redact};

#[cfg(test)]
#[path = "../devin_tests.rs"]
mod devin_tests;
#[cfg(test)]
#[path = "fusion_tests.rs"]
mod fusion_tests;

/// Trait allowing [`Devin::new`] to accept `String`, `&str`, `Option<String>`, etc.
pub trait IntoOptionString {
    fn into_option_string(self) -> Option<String>;
}

impl IntoOptionString for Option<String> {
    fn into_option_string(self) -> Option<String> {
        self
    }
}

impl IntoOptionString for Option<&str> {
    fn into_option_string(self) -> Option<String> {
        self.map(|s| s.to_string())
    }
}

impl IntoOptionString for String {
    fn into_option_string(self) -> Option<String> {
        Some(self)
    }
}

impl IntoOptionString for &str {
    fn into_option_string(self) -> Option<String> {
        Some(self.to_string())
    }
}

/// Devin provider implementation communicating via Connect-RPC with protobuf payloads.
pub struct Devin {
    id: String,
    cfg: ProviderConfig,
    defaults: ProviderDefaults,
    api_key: String,
    session_token: String,
    api_server_url: String,
    pricing: BTreeMap<String, Pricing>,
    connect_client: ConnectClient,
    catalog_cache: Mutex<Option<Vec<ModelInfo>>>,
    /// Families the catalog folded into, used to turn a family id plus the
    /// request's effort back into a concrete catalog id.
    families: Mutex<Vec<Family>>,
    backoff_base: Duration,
}

impl Devin {
    /// Construct a new Devin provider instance with both api_key and session_token.
    pub fn new(
        id: impl Into<String>,
        cfg: ProviderConfig,
        defaults: ProviderDefaults,
        api_key: impl IntoOptionString,
        session_token: impl IntoOptionString,
        api_server_url: impl IntoOptionString,
        pricing: BTreeMap<String, Pricing>,
    ) -> Result<Self, ProviderError> {
        let id = id.into();
        let api_key = api_key.into_option_string().unwrap_or_default();
        let session_token = session_token.into_option_string().unwrap_or_default();
        let api_server_url = api_server_url
            .into_option_string()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| cfg.base_url.clone());

        if api_server_url.trim().is_empty() {
            return Err(ProviderError::Config(format!(
                "provider '{id}' has empty api_server_url"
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

        let custom_headers: Vec<(String, String)> = cfg
            .headers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();

        let connect_client = ConnectClient::new(
            client,
            api_server_url.clone(),
            api_key.clone(),
            session_token.clone(),
            custom_headers,
        );

        Ok(Self {
            id,
            cfg,
            defaults,
            api_key,
            session_token,
            api_server_url,
            pricing,
            connect_client,
            catalog_cache: Mutex::new(None),
            families: Mutex::new(Vec::new()),
            backoff_base: crate::retry::DEFAULT_BACKOFF_BASE,
        })
    }

    #[cfg(test)]
    pub(crate) fn set_catalog_enabled(&mut self, enabled: bool) {
        self.cfg.catalog = enabled;
    }

    #[cfg(test)]
    pub(crate) fn with_backoff_base(mut self, base: Duration) -> Self {
        self.backoff_base = base;
        self
    }

    fn label(&self) -> String {
        crate::provider_label(&self.id)
    }

    pub fn api_server_url(&self) -> &str {
        &self.api_server_url
    }

    pub fn api_key(&self) -> &str {
        &self.api_key
    }

    pub fn session_token(&self) -> &str {
        &self.session_token
    }

    pub fn connect_client(&self) -> &ConnectClient {
        &self.connect_client
    }

    pub fn clear_catalog_cache(&self) {
        if let Ok(mut guard) = self.catalog_cache.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = self.families.lock() {
            guard.clear();
        }
    }

    fn vision_for(&self, model: &str) -> bool {
        self.cfg
            .models
            .iter()
            .find(|m| m.id == model)
            .is_none_or(|m| m.vision_or(true))
    }

    /// Reasoning levels the catalog offers for family `model`; empty for anything
    /// that is not a known family.
    fn family_efforts(&self, model: &str) -> Vec<Effort> {
        self.families
            .lock()
            .ok()
            .and_then(|g| g.iter().find(|f| f.id == model).map(Family::efforts))
            .unwrap_or_default()
    }

    /// Turn a family id into the catalog id serving `effort`. Ids that are not a
    /// known family — a concrete catalog id, a configured model, `adaptive` — are
    /// left alone.
    fn resolve_family(&self, model: &str, effort: Effort) -> Option<String> {
        let guard = self.families.lock().ok()?;
        let family = guard.iter().find(|f| f.id == model)?;
        let resolved = family.resolve(effort)?;
        if resolved == model {
            None
        } else {
            Some(resolved.to_string())
        }
    }

    fn configured_models(&self) -> Vec<ModelInfo> {
        let mut configured = Vec::new();
        let mut seen = HashSet::new();
        for m in &self.cfg.models {
            if !catalog::is_composite_fusion_uid(&m.id) && seen.insert(m.id.clone()) {
                configured.push(self.model_info(&m.id));
            }
        }
        configured
    }

    /// The one virtual model standing for Devin Fusion. Not requestable itself:
    /// the session runs on the lead's route, so it has no window, effort ladder
    /// or price of its own.
    fn fusion_entry(&self) -> ModelInfo {
        let mut info = self.model_info(pled_harness_types::FUSION_MODEL_ID);
        info.display_name = "Fusion".to_string();
        info.context_window = None;
        info.supports_reasoning = false;
        info.supported_efforts = Some(Vec::new());
        info.pricing = None;
        info
    }

    async fn fetch_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        if !self.cfg.catalog {
            let mut configured_models = self.configured_models();
            if !configured_models.is_empty() {
                configured_models.push(self.fusion_entry());
            }
            if let Ok(mut guard) = self.catalog_cache.lock() {
                *guard = Some(configured_models.clone());
            }
            return Ok(configured_models);
        }

        let req_bytes = encode_get_cli_model_configs_request(&self.session_token);
        let rpc_result = self
            .connect_client
            .unary(
                "/exa.api_server_pb.ApiServerService/GetCliModelConfigs",
                &req_bytes,
            )
            .await;

        let resp_bytes = match rpc_result.map_err(|err| err.named(&self.label())) {
            Ok(b) => b,
            Err(err) => {
                let url_redacted = redact(&self.api_server_url);
                log::warn!("failed to fetch Devin models from {url_redacted}: {err}");
                return Err(err);
            }
        };

        let response = match decode_get_cli_model_configs_response(&resp_bytes) {
            Ok(r) => r,
            Err(err) => {
                let url_redacted = redact(&self.api_server_url);
                log::warn!("failed to parse Devin models proto from {url_redacted}: {err}");
                return Err(ProviderError::Malformed(format!(
                    "failed to parse GetCliModelConfigs response: {err}"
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
        let mut seen: HashSet<String> = all_models.iter().map(|m| m.route.model.clone()).collect();

        // Catalog ids carry the effort as a suffix. Fold them into families so the
        // picker lists each model once and `/effort` selects the tier.
        let mut catalog_ids: Vec<String> = Vec::new();
        let mut display_names: BTreeMap<String, String> = BTreeMap::new();
        let mut context_windows: BTreeMap<String, u32> = BTreeMap::new();
        for model_cfg in response.models {
            if let Some(uid) = model_cfg.model_uid
                && !uid.is_empty()
                && !catalog::is_composite_fusion_uid(&uid)
                && seen.insert(uid.clone())
            {
                if let Some(dn) = model_cfg.display_name
                    && !dn.is_empty()
                {
                    display_names.insert(uid.clone(), dn);
                }
                if let Some(cw) = model_cfg.context_window {
                    context_windows.insert(uid.clone(), cw as u32);
                }
                catalog_ids.push(uid);
            }
        }

        let families = fold_families(catalog_ids.iter().map(|id| {
            (
                id.as_str(),
                display_names.get(id).map(String::as_str).unwrap_or(""),
            )
        }));

        for family in &families {
            // Every member of a family is the same model at a different effort, so
            // the display name and context window come from any of them.
            let representative = family
                .members
                .last()
                .map(|(_, id)| id.as_str())
                .unwrap_or(family.id.as_str());
            let mut info = self.model_info(&family.id);
            let family_efforts = family.efforts();
            if !family_efforts.is_empty() {
                info.supported_efforts = Some(family_efforts);
            }
            if let Some(dn) = display_names.get(representative) {
                info.display_name = catalog::family_display_name(dn);
            }
            if let Some(cw) = context_windows.get(representative) {
                info.context_window = Some(*cw);
            }
            if info.supported_efforts.is_none() {
                // The catalog is per-model effort metadata already: each member
                // id encodes one effort tier (ranks `none`/`minimal`/absent have
                // no `Effort` counterpart and are skipped).
                let efforts: Vec<Effort> = family
                    .members
                    .iter()
                    .filter_map(|(rank, _)| rank.and_then(rank_to_effort))
                    .collect();
                if !efforts.is_empty() {
                    info.supported_efforts = Some(efforts);
                }
            }
            all_models.push(info);
        }

        if let Ok(mut guard) = self.families.lock() {
            *guard = families;
        }

        // The composite uids are hidden above; Fusion is one entry whose halves
        // the user picks (spec 2026-12-09, F3).
        if !all_models.is_empty() {
            all_models.push(self.fusion_entry());
        }

        if let Ok(mut guard) = self.catalog_cache.lock() {
            *guard = Some(all_models.clone());
        }

        Ok(all_models)
    }
}

#[async_trait]
impl Provider for Devin {
    async fn prewarm(&self) {
        self.connect_client.prewarm().await;
    }

    async fn fetch_rate_limits(
        &self,
    ) -> Result<Option<Vec<pled_harness_types::RateWindowInfo>>, ProviderError> {
        let token = if !self.session_token.trim().is_empty() {
            self.session_token.as_str()
        } else {
            self.api_key.as_str()
        };
        if token.trim().is_empty() {
            return Ok(None);
        }
        crate::limits::devin::fetch(&self.connect_client, token)
            .await
            .map_err(|err| err.named(&self.label()))
    }

    fn id(&self) -> &str {
        &self.id
    }

    fn supports_fusion(&self) -> bool {
        true
    }

    /// Reasoning goes back with its signature (`wire.rs`).
    fn resends_reasoning(&self, _model: &str) -> bool {
        true
    }

    async fn complete(&self, mut req: CompletionRequest) -> Result<EventStream, ProviderError> {
        if req.model == pled_harness_types::FUSION_MODEL_ID {
            // A session in Fusion mode runs on the lead's route; this id only
            // reaches here from a client that sent it as a plain model.
            return Err(ProviderError::Config(format!(
                "{}: Fusion is a lead and a sidekick, not a model; choose both in the model picker",
                self.label()
            )));
        }
        let effort = req
            .effort
            .unwrap_or(self.defaults.effort.unwrap_or_default());

        // The picker offers families; the request has to name a concrete catalog id,
        // which is the family at the session's effort. The catalog is needed to know
        // the families at all, so fetch it once if nothing has yet.
        if self.cfg.catalog && self.families.lock().is_ok_and(|f| f.is_empty()) {
            // Transient catalog failures must not break a turn whose model id is
            // already concrete, but a geo block applies to every endpoint here.
            if let Err(err @ ProviderError::RegionBlocked { .. }) = self.fetch_models().await {
                return Err(err);
            }
        }
        // Pins name the selected family, not the effort-specific or assigned wire uid.
        let supports_vision = self.vision_for(&req.model);
        if let Some(resolved) = self.resolve_family(&req.model, effort) {
            log::debug!(
                "devin model {} at effort {} -> {resolved}",
                req.model,
                effort.as_str()
            );
            req.model = resolved;
        }

        let assignment_jwt = if req.model.eq_ignore_ascii_case("adaptive") {
            // Must be the same id the chat request sends in field 16: the assignment
            // token is bound to the conversation.
            let conversation_id = crate::devin::wire::conversation_id(&req);
            let latest_user_msg = req
                .messages
                .iter()
                .rev()
                .find(|m| m.role == Role::User)
                .map(|m| &**m);
            let req_bytes = encode_assign_model_request(
                &self.session_token,
                "adaptive",
                &conversation_id,
                latest_user_msg,
            );
            let resp_bytes = self
                .connect_client
                .unary(
                    "/exa.api_server_pb.ApiServerService/AssignModel",
                    &req_bytes,
                )
                .await
                .map_err(|err| err.named(&self.label()))?;
            let resp = decode_assign_model_response(&resp_bytes).map_err(|e| {
                ProviderError::Malformed(format!("failed to parse AssignModel response: {e}"))
            })?;
            let assignment = resp.assignment.ok_or_else(|| {
                ProviderError::Malformed(
                    "AssignModel response missing assignment field".to_string(),
                )
            })?;
            req.model = assignment.assigned_model_uid;
            Some(assignment.assignment_jwt)
        } else {
            None
        };

        let opener = DevinStreamOpener {
            connect_client: self.connect_client.clone(),
            session_token: self.session_token.clone(),
            req,
            provider: self.label(),
            defaults: self.defaults.clone(),
            cfg: self.cfg.clone(),
            stream_idle_secs: self.defaults.stream_idle_secs,
            effort,
            backoff_base: self.backoff_base,
            assignment_jwt,
            supports_vision,
        };

        opener
            .open(
                RetryBudget::new(self.defaults.max_retries)
                    .observed(opener.req.wait_observer.clone()),
            )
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

    fn fallback_models(&self) -> Vec<ModelInfo> {
        let mut models = self.configured_models();
        if !models.is_empty() {
            models.push(self.fusion_entry());
        }
        models
    }

    fn model_info(&self, model: &str) -> ModelInfo {
        let model_cfg = self.cfg.models.iter().find(|m| m.id == model);

        let display_name = model_cfg
            .and_then(|m| m.display_name.clone())
            .unwrap_or_else(|| prettify_model_name(model));

        // A per-model pin only; the catalog fills its own windows in
        // `fetch_models` and the registry resolves the rest
        // (`ProviderRegistry::context_window`).
        let context_window = model_cfg.and_then(|m| m.context_window);

        let supports_reasoning = model_cfg
            .and_then(|m| m.reasoning)
            .or(self.cfg.reasoning)
            .unwrap_or(true);

        // The stream names the effort-specific uid; the picker names its family.
        let pricing = self.pricing.get(model).copied().or_else(|| {
            if self.pricing.is_empty() {
                return None;
            }
            let families = self.families.lock().ok()?;
            let family = families
                .iter()
                .find(|f| f.members.iter().any(|(_, id)| id == model))?;
            self.pricing.get(&family.id).copied()
        });

        let mut info = ModelInfo {
            route: ModelRoute::new(self.id.clone(), model),
            display_name,
            context_window,
            supports_reasoning,
            supports_vision: self.vision_for(model),
            supported_efforts: model_cfg
                .and_then(|m| m.efforts.clone())
                .or_else(|| Some(self.family_efforts(model)).filter(|efforts| !efforts.is_empty())),
            pricing,
            kind: crate::model_meta::kind_from_id(model),
            ..ModelInfo::default()
        };
        crate::model_meta::finish(&mut info);
        info
    }
}

/// Map a family-member effort rank (see `catalog::EFFORT_TIERS`) back to an
/// [`Effort`]; `none`/`minimal` have no counterpart.
fn rank_to_effort(rank: u8) -> Option<Effort> {
    match rank {
        2 => Some(Effort::Low),
        3 => Some(Effort::Medium),
        4 => Some(Effort::High),
        5 => Some(Effort::XHigh),
        6 => Some(Effort::Max),
        _ => None,
    }
}
