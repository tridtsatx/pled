//! Resolve the provider and model route used for image and video generation.

use std::sync::Arc;

use pled_harness_types::media::MediaKind;
use pled_harness_types::{ModelInfo, ModelKind, ModelRoute};

use super::ProviderRegistry;
use crate::{Provider, ProviderError};

const PREFERRED_IMAGE_PROVIDERS: &[&str] = &[
    "alibaba-token-plan",
    "alibaba-token-plan-cn",
    "alibaba",
    "alibaba-cn",
    "openai-api",
    "gemini",
    "xai",
];

const PREFERRED_VIDEO_PROVIDERS: &[&str] = &[
    "alibaba-token-plan",
    "alibaba-token-plan-cn",
    "alibaba",
    "alibaba-cn",
    "gemini",
    "openai-api",
    "xai",
];

/// A resolved media generation route with its live provider handle and catalog metadata.
pub struct MediaRouteTarget {
    pub route: ModelRoute,
    pub provider: Arc<dyn Provider>,
    pub info: ModelInfo,
}

impl ProviderRegistry {
    /// Resolve the provider/model route for generating `kind` media, obeying
    /// `allowed_models` and `privacy.zdr_only`.
    ///
    /// Precedence:
    /// 1. Explicit `requested` route (fails loudly if invalid, disallowed, or unsupported).
    /// 2. Configured `[media].image_model` / `[media].video_model` route.
    /// 3. First matching model from preferred providers for `kind`.
    /// 4. Any other registered non-CLI provider supporting `kind` with a matching model.
    pub async fn resolve_media_route(
        &self,
        kind: MediaKind,
        requested: Option<&str>,
        configured: Option<&str>,
    ) -> Result<MediaRouteTarget, ProviderError> {
        let explicit = requested
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| configured.map(str::trim).filter(|s| !s.is_empty()));
        if let Some(raw) = explicit {
            let route = self
                .parse_explicit_route(raw, |p| p.supports_media(kind))
                .ok_or_else(|| {
                    ProviderError::Config(format!("invalid {} model '{raw}'", kind.as_str()))
                })?;
            self.check_model_allowed(&route)?;
            let provider = self
                .resolve_provider(&route.provider)
                .await
                .ok_or_else(|| {
                    ProviderError::Config(format!(
                        "unknown {} provider '{}'",
                        kind.as_str(),
                        route.provider
                    ))
                })?;
            self.check_zdr(&route)?;
            if !provider.supports_media(kind) {
                return Err(ProviderError::Config(format!(
                    "provider '{}' does not support {} generation",
                    route.provider,
                    kind.as_str()
                )));
            }
            let info = self
                .catalog_cache
                .stated_model(&route.provider, &route.model)
                .unwrap_or_else(|| provider.model_info(&route.model));
            return Ok(MediaRouteTarget {
                route,
                provider,
                info,
            });
        }

        let target_model_kind = match kind {
            MediaKind::Image => ModelKind::Image,
            MediaKind::Video => ModelKind::Video,
        };
        let preferred = match kind {
            MediaKind::Image => PREFERRED_IMAGE_PROVIDERS,
            MediaKind::Video => PREFERRED_VIDEO_PROVIDERS,
        };

        let candidates: Vec<(String, Arc<dyn Provider>)> = self
            .providers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|(id, p)| {
                self.is_provider_allowed(id)
                    && p.supports_media(kind)
                    && p.loop_transport().is_none()
            })
            .map(|(k, v)| (k.clone(), Arc::clone(v)))
            .collect();

        let mut models = Vec::new();
        for (id, provider) in candidates {
            let list = self
                .catalog_cache
                .get_models_for_provider(&id, &provider)
                .await;
            models.extend(list);
        }
        self.prepare_catalog(&mut models);
        models.retain(|m| m.kind == target_model_kind);

        for &pref in preferred {
            for model in models.iter().filter(|m| m.route.provider == pref) {
                if let Some(target) = self.try_media_candidate(kind, model).await {
                    return Ok(target);
                }
            }
        }
        for model in models
            .iter()
            .filter(|m| !preferred.contains(&m.route.provider.as_str()))
        {
            if let Some(target) = self.try_media_candidate(kind, model).await {
                return Ok(target);
            }
        }

        let key = match kind {
            MediaKind::Image => "[media].image_model",
            MediaKind::Video => "[media].video_model",
        };
        Err(ProviderError::Config(format!(
            "no {} generation model configured or available; set a provider API key or {key}",
            kind.as_str()
        )))
    }

    async fn try_media_candidate(
        &self,
        kind: MediaKind,
        model: &ModelInfo,
    ) -> Option<MediaRouteTarget> {
        if self.check_model_allowed(&model.route).is_err() || self.check_zdr(&model.route).is_err()
        {
            return None;
        }
        let provider = self.resolve_provider(&model.route.provider).await?;
        if !provider.supports_media(kind) {
            return None;
        }
        Some(MediaRouteTarget {
            route: model.route.clone(),
            provider,
            info: model.clone(),
        })
    }
}
