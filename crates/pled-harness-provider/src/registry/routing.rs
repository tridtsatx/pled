//! Parse and select model routes, enforcing allowlists and provider fallbacks.

use std::sync::Arc;

use pled_harness_types::{Config, ModelInfo, ModelKind, ModelRoute, ProviderConfig};

use super::ProviderRegistry;
use crate::{Provider, ProviderError};

/// The route a session opens with when nothing names one explicitly.
///
/// `[provider].default` wins, as it always has. When it is absent, a provider
/// that declares a `default_model` supplies both halves of the route — that is
/// the whole point of declaring it: a new provider becomes the default for its
/// own model without a second edit. Ties between such providers go to the
/// higher `priority`, then the alphabetically first id.
pub fn resolve_default_route(cfg: &Config) -> Option<ModelRoute> {
    resolve_default_route_with(
        cfg,
        pled_harness_types::BUILTIN_PROVIDER_IDS.iter().copied(),
    )
}

/// Like [`resolve_default_route`], parsing `[provider].default` against
/// configured providers plus `extra_known` (e.g. live registered provider IDs).
pub fn resolve_default_route_with<'a>(
    cfg: &Config,
    extra_known: impl IntoIterator<Item = &'a str>,
) -> Option<ModelRoute> {
    if let Some(route) = cfg
        .default_route_with(extra_known)
        .filter(|r| crate::model_meta::kind_from_id(&r.model) == ModelKind::Chat)
        .filter(|r| cfg.is_model_allowed(r))
    {
        return Some(route);
    }
    for id in cfg.provider_order() {
        if let Some(model) = cfg
            .providers
            .get(id)
            .and_then(ProviderConfig::default_model)
            && crate::model_meta::kind_from_id(model) == ModelKind::Chat
        {
            let route = ModelRoute::new(id, model);
            if cfg.is_model_allowed(&route) {
                return Some(route);
            }
        }
    }
    None
}

impl ProviderRegistry {
    /// Parse an explicit media or STT route without silently folding an unknown
    /// provider prefix onto the default chat provider.
    pub(super) fn parse_explicit_route(
        &self,
        raw: &str,
        supports: impl Fn(&Arc<dyn Provider>) -> bool,
    ) -> Option<ModelRoute> {
        let raw = raw.trim();
        if raw.is_empty() {
            return None;
        }
        let ids = self.ids();
        if let Some((prefix, rest)) = raw.split_once('/') {
            let prefix = prefix.trim();
            let rest = rest.trim();
            if prefix.is_empty() || rest.is_empty() {
                return None;
            }
            if ids.iter().any(|id| id == prefix) {
                return Some(ModelRoute::new(prefix, rest));
            }
            if crate::builtin::find_builtin(prefix).is_none() {
                let providers = self.providers.read().unwrap_or_else(|p| p.into_inner());
                if let Some((id, _)) = providers.iter().find(|(id, p)| {
                    supports(p) && self.catalog_cache.stated_model(id, raw).is_some()
                }) {
                    return Some(ModelRoute::new(id.clone(), raw));
                }
            }
            return Some(ModelRoute::new(prefix, rest));
        }
        let fallback = self
            .default_route()
            .map(|r| r.provider)
            .or_else(|| self.ordered_ids().into_iter().next())?;
        Some(ModelRoute::new(fallback, raw))
    }

    /// Set the default route outright, including to `None`.
    /// Non-chat models (embeddings, images, audio, etc.) are never accepted as defaults.
    pub fn set_default_route(&self, route: Option<ModelRoute>) {
        let chat_only = route.filter(|r| self.is_chat_route(r));
        *self
            .default_route
            .write()
            .unwrap_or_else(|p| p.into_inner()) = chat_only;
    }

    /// Whether `route` resolves to a chat model (consulting cached catalog metadata
    /// first, then the provider's static `model_info`, then `kind_from_id`).
    pub fn is_chat_route(&self, route: &ModelRoute) -> bool {
        if let Some(kind) = self
            .catalog_cache
            .get_cached_models(&route.provider)
            .and_then(|models| {
                models
                    .into_iter()
                    .find(|m| m.route.model == route.model)
                    .map(|m| m.kind)
            })
        {
            return kind == ModelKind::Chat;
        }
        let static_kind = self
            .get(&route.provider)
            .map(|p| p.model_info(&route.model).kind)
            .unwrap_or(ModelKind::Chat);
        static_kind == ModelKind::Chat
            && crate::model_meta::kind_from_id(&route.model) == ModelKind::Chat
    }

    /// Pick a default chat route, preferring the configured default when it is
    /// a chat model (and matches `preferred_provider` if given), then the first
    /// chat model from `preferred_provider`, then the first chat model overall.
    /// Non-chat models (embeddings, images, audio, etc.) are always skipped.
    pub async fn default_chat_route(&self, preferred_provider: Option<&str>) -> Option<ModelRoute> {
        let default = self.default_route().filter(|r| {
            self.is_chat_route(r) && self.is_model_allowed(r) && self.check_zdr(r).is_ok()
        });
        if let Some(ref route) = default
            && preferred_provider.is_none_or(|p| route.provider == p)
        {
            return Some(route.clone());
        }
        let models = self.list_all_models().await;
        if let Some(provider) = preferred_provider
            && let Some(model) = models
                .iter()
                .find(|m| m.kind == ModelKind::Chat && m.route.provider == provider)
        {
            return Some(model.route.clone());
        }
        default.or_else(|| {
            models
                .into_iter()
                .find(|m| m.kind == ModelKind::Chat)
                .map(|m| m.route)
        })
    }

    pub fn default_route(&self) -> Option<ModelRoute> {
        self.default_route
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Whether `provider` can serve any model under `[provider] allowed_models`.
    pub fn is_provider_allowed(&self, provider: &str) -> bool {
        let defaults = self.defaults.read().unwrap_or_else(|p| p.into_inner());
        pled_harness_types::config::allowlist::is_provider_allowed(
            &defaults.allowed_models,
            provider,
        )
    }

    /// Whether `route` is permitted by `[provider] allowed_models`.
    pub fn is_model_allowed(&self, route: &ModelRoute) -> bool {
        let defaults = self.defaults.read().unwrap_or_else(|p| p.into_inner());
        defaults.is_model_allowed(route)
    }

    /// Verify `route` is permitted by `[provider] allowed_models`.
    pub fn check_model_allowed(&self, route: &ModelRoute) -> Result<(), ProviderError> {
        let defaults = self.defaults.read().unwrap_or_else(|p| p.into_inner());
        defaults
            .check_model_allowed(route)
            .map_err(ProviderError::Config)
    }

    /// Filter a model list in place against `[provider] allowed_models`.
    pub fn filter_allowed_models(&self, models: &mut Vec<ModelInfo>) {
        let defaults = self.defaults.read().unwrap_or_else(|p| p.into_inner());
        if !pled_harness_types::config::allowlist::is_active(&defaults.allowed_models) {
            return;
        }
        models.retain(|m| defaults.is_model_allowed(&m.route));
    }

    /// The model of `near`'s provider that fills a helper role at `tier` instead of
    /// `near` ([`crate::tier::pick_instead_of`]), from what is already known about its
    /// catalog — nothing waits on the network. With a `min_window` and nothing at
    /// `tier` that holds it, the next tiers up are tried. `None` leaves the role on
    /// `near`: no such model, none cheaper than `near` where `near` would do, a CLI
    /// transport (it cannot take a side request), or a provider that is not registered.
    pub fn role_route(
        &self,
        near: &ModelRoute,
        tier: pled_harness_types::ModelTier,
        min_window: Option<u32>,
        accept: &dyn Fn(&ModelInfo) -> bool,
    ) -> Option<ModelRoute> {
        let provider = near.provider.as_str();
        let handle = self.get(provider)?;
        if handle.loop_transport().is_some() || !self.is_provider_allowed(provider) {
            return None;
        }
        let (mut models, _) = self.catalog_cache.models_nowait(provider, &handle);
        self.filter_allowed_models(&mut models);
        self.enrich_models(&mut models);
        let zdr_only = self.zdr_only();
        let mut wanted = Some(tier);
        while let Some(tier) = wanted {
            if let Some(found) =
                crate::tier::pick_instead_of(&models, near, tier, min_window, zdr_only, accept)
            {
                return Some(found.route.clone());
            }
            wanted = min_window.and(tier.up());
        }
        None
    }

    /// Resolve route to provider. Before a turn uses a provider whose credential
    /// came from the store, `access_token` is consulted so an expired token is refreshed.
    ///
    /// When the named provider is gone from the config (a hot reload dropped it)
    /// or its credential cannot be used, the walk follows that provider's
    /// `fallbacks` and the same for each one after it, in declaration order. A
    /// provider already visited is never revisited, so a cycle in the config
    /// terminates instead of looping; the first error is what the caller sees
    /// if nothing in the chain can serve the route.
    pub async fn resolve(&self, route: &ModelRoute) -> Result<Arc<dyn Provider>, ProviderError> {
        self.check_model_allowed(route)?;
        let mut current = route.clone();
        let mut visited: Vec<String> = Vec::new();
        loop {
            self.check_zdr(&current)?;
            if let Some(provider) = self.resolve_one(&current).await {
                return Ok(provider);
            }
            let next = self
                .fallback_for(&current.provider)
                .filter(|id| !visited.iter().any(|seen| seen == id))
                .filter(|id| {
                    self.is_model_allowed(&ModelRoute::new(id.clone(), current.model.clone()))
                });
            match next {
                Some(id) => {
                    visited.push(current.provider.clone());
                    log::warn!(
                        "provider '{}' cannot serve {}; falling back to '{id}'",
                        current.provider,
                        current.model
                    );
                    current = ModelRoute::new(id, current.model.clone());
                }
                None => {
                    return Err(ProviderError::Config(format!(
                        "unknown provider '{}'",
                        route.provider
                    )));
                }
            }
        }
    }

    /// The provider `id` with its stored credential refreshed, for a request that is
    /// not a turn (the saved usage resets); no allowlist, ZDR or fallback applies.
    pub async fn resolve_provider(&self, id: &str) -> Option<Arc<dyn Provider>> {
        self.resolve_one(&ModelRoute::new(id, "")).await
    }

    /// The first fallback of `id` that is not already being tried.
    fn fallback_for(&self, id: &str) -> Option<String> {
        let configs = self.configs.read().unwrap_or_else(|p| p.into_inner());
        configs
            .get(id)
            .and_then(|cfg| cfg.fallbacks.first().cloned())
    }

    /// Parse user input (`/model`, CLI, config) into a route.
    ///
    /// A bare model id that some provider names as its `default_model` lands on
    /// that provider, which is what makes a declaratively added provider usable
    /// without also editing `[provider].default`. Otherwise the default route
    /// decides, and finally the first provider in configured order.
    pub fn parse_route(&self, s: &str) -> Option<ModelRoute> {
        let ids = self.ids();
        let trimmed = s.trim();
        if !trimmed.is_empty()
            && !trimmed.contains('/')
            && let Some(provider) = self.provider_for_model(trimmed)
        {
            return Some(ModelRoute::new(provider, trimmed));
        }
        let fallback = self
            .default_route()
            .map(|r| r.provider)
            .or_else(|| self.ordered_ids().into_iter().next());
        ModelRoute::parse(trimmed, ids.iter().map(String::as_str), fallback.as_deref())
    }

    /// The highest-priority provider that names `model` as its `default_model`.
    fn provider_for_model(&self, model: &str) -> Option<String> {
        // The order is taken first and the lock dropped: `ordered_ids` takes the
        // same `configs` lock, and `std::sync::RwLock` is not reentrant, so
        // holding it across that call can park a reader behind a waiting writer.
        let ordered = self.ordered_ids();
        let configs = self.configs.read().unwrap_or_else(|p| p.into_inner());
        ordered.into_iter().find(|id| {
            configs
                .get(id)
                .and_then(ProviderConfig::default_model)
                .is_some_and(|declared| declared == model)
        })
    }

    /// Provider ids in the order a bare name should try them: highest
    /// `priority` first, alphabetically otherwise. Mirrors
    /// [`pled_harness_types::Config::provider_order`] for the in-memory registry, which
    /// also holds synthesized entries that are in no config file.
    ///
    /// Owned strings, not borrows: the caller must be free to drop the lock
    /// before it uses the result.
    pub(super) fn ordered_ids(&self) -> Vec<String> {
        let configs = self.configs.read().unwrap_or_else(|p| p.into_inner());
        let mut ids: Vec<(i32, &String)> = configs.iter().map(|(id, c)| (c.priority, id)).collect();
        if ids.iter().any(|(priority, _)| *priority != 0) {
            ids.sort_by(|(pa, a), (pb, b)| pb.cmp(pa).then_with(|| a.cmp(b)));
        }
        ids.into_iter().map(|(_, id)| id.clone()).collect()
    }
}
