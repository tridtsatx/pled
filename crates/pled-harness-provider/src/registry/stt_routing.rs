//! Resolve the provider and model route used for speech-to-text requests.

use std::sync::Arc;

use pled_harness_types::{ModelInfo, ModelKind, ModelRoute};

use super::ProviderRegistry;
use crate::{Provider, ProviderError};

/// Ordered preference for automatic STT route selection when neither the request
/// nor `[voice].model` pins a route.
const PREFERRED_STT_PROVIDERS: &[&str] = &[
    "deepgram",
    "elevenlabs",
    "openai-api",
    "groq",
    "mistral",
    "fireworks-ai",
    "togetherai",
    "deepinfra",
    "siliconflow",
    "siliconflow-cn",
    "zai",
    "zhipuai",
    "alibaba-token-plan",
    "alibaba-token-plan-cn",
    "alibaba",
    "alibaba-cn",
];

/// Builtin providers whose `/chat/completions` endpoint accepts OpenAI-style `input_audio`.
const CHAT_AUDIO_FALLBACK_PROVIDERS: &[&str] = &[
    "openrouter",
    "gemini",
    "openai-api",
    "alibaba",
    "alibaba-cn",
    "alibaba-token-plan",
    "alibaba-token-plan-cn",
];

/// A resolved STT route together with its live provider handle and catalog metadata.
pub struct SttRoute {
    pub route: ModelRoute,
    pub provider: Arc<dyn Provider>,
    pub info: ModelInfo,
}

impl ProviderRegistry {
    /// Choose the STT provider and model obeying `allowed_models` and `privacy.zdr_only`.
    ///
    /// Precedence:
    /// 1. Explicit `requested` route (fails loudly if invalid or disallowed).
    /// 2. Configured `[voice].model` route (fails loudly if invalid or disallowed).
    /// 3. Dedicated `ModelKind::Stt` models on [`PREFERRED_STT_PROVIDERS`].
    /// 4. Any other registered provider advertising a `ModelKind::Stt` model.
    /// 5. Any audio-capable chat model (`supports_audio == true`).
    pub async fn resolve_stt_route(
        &self,
        requested: Option<&str>,
        configured: Option<&str>,
    ) -> Result<SttRoute, ProviderError> {
        let explicit = requested
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| configured.map(str::trim).filter(|s| !s.is_empty()));
        if let Some(raw) = explicit {
            let route = self
                .parse_explicit_route(raw, |p| p.supports_stt())
                .ok_or_else(|| ProviderError::Config(format!("invalid voice model '{raw}'")))?;
            self.check_model_allowed(&route)?;
            let provider = self
                .resolve_provider(&route.provider)
                .await
                .ok_or_else(|| {
                    ProviderError::Config(format!("unknown STT provider '{}'", route.provider))
                })?;
            self.check_zdr(&route)?;
            if !provider.supports_stt() {
                return Err(ProviderError::Config(format!(
                    "provider '{}' does not support speech-to-text",
                    route.provider
                )));
            }
            let info = self.stt_model_info(&provider, &route);
            if matches!(
                info.kind,
                ModelKind::Tts
                    | ModelKind::Image
                    | ModelKind::Video
                    | ModelKind::Embedding
                    | ModelKind::Rerank
            ) {
                return Err(ProviderError::Config(format!(
                    "voice model '{route}' is a {} model and cannot transcribe speech; choose an STT model or clear [voice].model",
                    info.kind.as_str()
                )));
            }
            return Ok(SttRoute {
                route,
                provider,
                info,
            });
        }

        // Query STT-capable non-CLI providers directly so cold catalogs still resolve
        // without spawning external CLI loop transports.
        let stt_providers: Vec<(String, Arc<dyn Provider>)> = self
            .providers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|(id, p)| {
                self.is_provider_allowed(id) && p.supports_stt() && p.loop_transport().is_none()
            })
            .map(|(k, v)| (k.clone(), Arc::clone(v)))
            .collect();
        let mut models = Vec::new();
        for (id, provider) in stt_providers {
            let list = self
                .catalog_cache
                .get_models_for_provider(&id, &provider)
                .await;
            models.extend(list);
        }
        self.prepare_catalog(&mut models);
        models.retain(|m| m.is_stt_capable());

        // 1. Preferred dedicated STT providers.
        for &pref in PREFERRED_STT_PROVIDERS {
            for model in models
                .iter()
                .filter(|m| m.route.provider == pref && m.kind == ModelKind::Stt)
            {
                if let Some(resolved) = self.try_stt_candidate(model).await {
                    return Ok(resolved);
                }
            }
        }
        // 2. Any other dedicated STT model (e.g. custom whisper.cpp / speaches / vLLM).
        for model in models.iter().filter(|m| {
            m.kind == ModelKind::Stt
                && !PREFERRED_STT_PROVIDERS.contains(&m.route.provider.as_str())
        }) {
            if let Some(resolved) = self.try_stt_candidate(model).await {
                return Ok(resolved);
            }
        }
        // 3. Audio-capable chat models on providers known to accept `input_audio`
        // (plus custom non-builtin endpoints).
        for model in models.iter().filter(|m| {
            m.kind == ModelKind::Chat
                && m.supports_audio
                && (CHAT_AUDIO_FALLBACK_PROVIDERS.contains(&m.route.provider.as_str())
                    || crate::builtin::find_builtin(&m.route.provider).is_none())
        }) {
            if let Some(resolved) = self.try_stt_candidate(model).await {
                return Ok(resolved);
            }
        }

        Err(ProviderError::Config(
            "no speech-to-text model configured or available; set a provider API key or [voice].model"
                .to_string(),
        ))
    }

    async fn try_stt_candidate(&self, model: &ModelInfo) -> Option<SttRoute> {
        if self.check_model_allowed(&model.route).is_err() || self.check_zdr(&model.route).is_err()
        {
            return None;
        }
        let provider = self.resolve_provider(&model.route.provider).await?;
        if !provider.supports_stt() {
            return None;
        }
        Some(SttRoute {
            route: model.route.clone(),
            provider,
            info: model.clone(),
        })
    }

    fn stt_model_info(&self, provider: &Arc<dyn Provider>, route: &ModelRoute) -> ModelInfo {
        self.catalog_cache
            .stated_model(&route.provider, &route.model)
            .unwrap_or_else(|| provider.model_info(&route.model))
    }
}
