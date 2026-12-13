//! [`Provider`] adapter for external CLI [`LoopTransport`]s (`claude-sub`, `antigravity`).

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use pled_harness_transport::{
    ANTIGRAVITY_ID, CLAUDE_ID, LoopTransport, MCP_SERVER_NAME, TransportModel,
};
use pled_harness_types::{Effort, ModelInfo, ModelKind, ModelRoute, prettify_model_name};

use crate::{CompletionRequest, EventStream, Provider, ProviderError};

#[cfg(test)]
#[path = "transport_tests.rs"]
mod transport_tests;

/// Maximum cached model descriptors kept in memory by one [`TransportProvider`].
/// Owned by the provider and freed when the provider is dropped or replaced on reload.
const MAX_CACHED_MODELS: usize = 256;

/// Fallback context window for Claude Code subscription models before
/// `list_models()` has populated the cache.
const CLAUDE_DEFAULT_CONTEXT_WINDOW: u32 = 1_000_000;

/// Cached per-model metadata from the latest `transport.models()` call.
#[derive(Clone, Debug)]
struct CachedModel {
    info: ModelInfo,
    default_effort: Option<Effort>,
}

/// Bridges a [`LoopTransport`] into [`ProviderRegistry`] so route parsing, model
/// listing, wire tool naming, and effort clamping work uniformly with HTTP providers.
pub struct TransportProvider {
    id: String,
    transport: Arc<dyn LoopTransport>,
    /// When `true` (`antigravity`), `list_models()` checks `status().installed`
    /// first so an uninstalled CLI is never spawned just to list models.
    require_installed_for_models: bool,
    /// Last models returned by `transport.models()`, capped at [`MAX_CACHED_MODELS`].
    /// Owner: this `TransportProvider`; freed on drop or cleared on replacement.
    cached_models: RwLock<BTreeMap<String, CachedModel>>,
}

impl TransportProvider {
    pub fn new(transport: Arc<dyn LoopTransport>) -> Self {
        let id = transport.id().to_string();
        let require_installed_for_models = id == ANTIGRAVITY_ID;
        Self {
            id,
            transport,
            require_installed_for_models,
            cached_models: RwLock::new(BTreeMap::new()),
        }
    }

    pub fn transport(&self) -> Arc<dyn LoopTransport> {
        Arc::clone(&self.transport)
    }

    /// Map a [`TransportModel`] into Pled Harness's [`ModelInfo`] catalog row.
    pub fn model_from_transport(provider_id: &str, model: &TransportModel) -> ModelInfo {
        let supports_reasoning = !model.efforts.is_empty();
        let display_name = if model.display_name.trim().is_empty() {
            prettify_model_name(&model.id)
        } else {
            model.display_name.clone()
        };
        ModelInfo {
            route: ModelRoute::new(provider_id, &model.id),
            display_name,
            context_window: model.context_window,
            supports_reasoning,
            supports_vision: true,
            supported_efforts: if supports_reasoning {
                Some(model.efforts.clone())
            } else {
                None
            },
            pricing: None,
            max_output: None,
            kind: ModelKind::Chat,
            intelligence: None,
            tokens_per_sec: None,
            measured_tps: None,
            price_kind: Default::default(),
            promo: None,
            ..ModelInfo::default()
        }
    }
}

#[async_trait]
impl Provider for TransportProvider {
    fn id(&self) -> &str {
        &self.id
    }

    async fn complete(&self, _req: CompletionRequest) -> Result<EventStream, ProviderError> {
        Err(ProviderError::Config(format!(
            "provider '{}' is a loop transport and does not support direct HTTP completions; \
             turns must run through the external transport engine",
            self.id
        )))
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        if self.require_installed_for_models {
            let status = self.transport.status().await;
            if !status.installed {
                if let Ok(mut cache) = self.cached_models.write() {
                    cache.clear();
                }
                return Ok(Vec::new());
            }
        }

        let raw = self
            .transport
            .models()
            .await
            .map_err(|e| ProviderError::Transport(e.to_string()))?;

        let mut next_cache = BTreeMap::new();
        let mut infos = Vec::with_capacity(raw.len().min(MAX_CACHED_MODELS));
        for model in raw.into_iter().take(MAX_CACHED_MODELS) {
            let info = Self::model_from_transport(&self.id, &model);
            next_cache.insert(
                model.id,
                CachedModel {
                    info: info.clone(),
                    default_effort: model.default_effort,
                },
            );
            infos.push(info);
        }

        if let Ok(mut cache) = self.cached_models.write() {
            *cache = next_cache;
        }
        Ok(infos)
    }

    fn model_info(&self, model: &str) -> ModelInfo {
        if let Ok(cache) = self.cached_models.read()
            && let Some(cached) = cache.get(model)
        {
            return cached.info.clone();
        }
        let (context_window, supported_efforts) = if self.id == CLAUDE_ID {
            (
                Some(CLAUDE_DEFAULT_CONTEXT_WINDOW),
                Some(Effort::ALL.to_vec()),
            )
        } else {
            (None, None)
        };
        ModelInfo {
            route: ModelRoute::new(&self.id, model),
            display_name: prettify_model_name(model),
            context_window,
            supports_reasoning: true,
            supports_vision: true,
            supported_efforts,
            pricing: None,
            max_output: None,
            kind: ModelKind::Chat,
            intelligence: None,
            tokens_per_sec: None,
            measured_tps: None,
            price_kind: Default::default(),
            promo: None,
            ..ModelInfo::default()
        }
    }

    fn wire_tool_name<'a>(&self, name: &'a str) -> Cow<'a, str> {
        match self.id.as_str() {
            CLAUDE_ID => Cow::Owned(format!("mcp__{MCP_SERVER_NAME}__{name}")),
            ANTIGRAVITY_ID => Cow::Owned(format!("mcp_{MCP_SERVER_NAME}_{name}")),
            _ => Cow::Borrowed(name),
        }
    }

    fn prompt_cache_ttl(&self, _model: &str) -> Option<std::time::Duration> {
        None
    }

    fn default_effort(&self, model: &str) -> Option<Effort> {
        self.cached_models
            .read()
            .ok()
            .and_then(|cache| cache.get(model).and_then(|m| m.default_effort))
    }

    fn loop_transport(&self) -> Option<Arc<dyn LoopTransport>> {
        Some(Arc::clone(&self.transport))
    }
}
