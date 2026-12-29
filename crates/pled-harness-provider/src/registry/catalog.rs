//! Cache, fetch and enrich provider model catalogs.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use pled_harness_types::{ModelInfo, ModelRoute, PriceKind, Pricing};

use super::ProviderRegistry;
use crate::Provider;
use crate::catalog_cache::CatalogCache;
use crate::reference::ReferenceCatalog;
use crate::reference::enrich::{Pins, PriceSource};

impl ProviderRegistry {
    pub fn with_catalog_cache(mut self, cache: Arc<CatalogCache>) -> Self {
        self.catalog_cache = cache;
        self.tiers.clear();
        self
    }

    pub fn catalog_cache(&self) -> Arc<CatalogCache> {
        Arc::clone(&self.catalog_cache)
    }

    pub fn set_cache_path(&self, path: PathBuf) {
        // The effort ladders learned from 400s live next to the catalog.
        crate::learned_efforts::global()
            .use_file(path.with_file_name(crate::learned_efforts::FILE_NAME));
        self.catalog_cache.set_cache_path(path);
    }

    pub fn set_ttl_secs(&self, ttl: u64) {
        self.catalog_cache.set_ttl_secs(ttl);
    }

    /// The reference catalog the model lists are filled from.
    pub fn reference(&self) -> Arc<ReferenceCatalog> {
        Arc::clone(&self.reference)
    }

    /// The promo windows the model lists carry (`ModelInfo.promo`).
    pub fn promos(&self) -> Arc<crate::promo::PromoBoard> {
        Arc::clone(&self.promos)
    }

    /// What real traffic taught about each route's prompt cache (`Session::cache_profile`).
    pub fn cache_board(&self) -> &crate::cache_board::CacheBoard {
        &self.cache_board
    }

    /// Measured output speeds the model lists carry (`ModelInfo.measured_tps`).
    pub fn measured_speeds(&self) -> &crate::measured::MeasuredSpeeds {
        &self.measured
    }

    /// Warm the model catalog in the background: the reference catalog's disk
    /// copy (refetched when stale) and every API provider's list. External-CLI
    /// (loop transport) catalogs are not warmed here, see [`Self::prefetch_providers`].
    pub async fn prefetch(&self) {
        self.reference.ensure().await;
        self.promos.ensure().await;
        self.prefetch_providers().await;
        // Warm-up itself can outlast the first idle trim, even on cache hits.
        self.catalog_cache.refresh_finished.notify_one();
    }

    /// Daemon housekeeping: warm-up or a provider/promo refresh ended. Unlike
    /// per-request waiters, `notify_one` keeps a wake between accept-loop waits.
    /// Reference loads have their own wake to update session context windows.
    pub async fn catalog_refresh_finished(&self) {
        tokio::select! {
            _ = self.catalog_cache.refresh_finished.notified() => {}
            _ = self.promos.refresh_finished.notified() => {}
        }
    }

    /// Fetch the catalog of every allowed provider that is an HTTP API. A loop
    /// transport (Claude Code, Antigravity CLI) is skipped: listing its models
    /// spawns the CLI (`agy acp` stays alive afterwards), which is a cost nobody
    /// asked for at daemon start. Its catalog is fetched the first time something
    /// wants it: the model picker (`list_models_nowait` / `list_all_models`) or a
    /// turn on that provider.
    pub(super) async fn prefetch_providers(&self) {
        let providers: Vec<(String, Arc<dyn Provider>)> = self
            .providers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|(id, p)| self.is_provider_allowed(id) && p.loop_transport().is_none())
            .map(|(k, v)| (k.clone(), Arc::clone(v)))
            .collect();
        // Concurrent: the warm-up lasts as long as the slowest provider (bounded
        // by the refresh timeout), not the sum of them.
        let cache = &self.catalog_cache;
        futures::future::join_all(
            providers
                .iter()
                .map(|(id, provider)| cache.get_models_for_provider(id, provider)),
        )
        .await;
    }

    /// The tier `route` is rated into, from what is already known about its
    /// provider's catalog — nothing waits on the network. `None` when the
    /// provider is not registered or its catalog does not list the model.
    /// Rating rates the provider's whole list (tiers are assigned per list); the
    /// answer is kept until the list, the reference index or the config changes.
    pub fn model_tier(&self, route: &ModelRoute) -> Option<pled_harness_types::ModelTier> {
        self.tiers.get_or_rate(
            || self.catalog_cache.generation(),
            self.reference.snapshot(),
            route,
            || {
                let handle = self.get(&route.provider)?;
                let (mut models, _) = self.catalog_cache.models_nowait(&route.provider, &handle);
                self.enrich_models(&mut models);
                models.into_iter().find(|m| m.route == *route)?.tier
            },
        )
    }

    /// Catalog of every provider (cached immediately; refreshed in background when stale),
    /// filtered by `[provider] allowed_models`.
    pub async fn list_all_models(&self) -> Vec<ModelInfo> {
        let providers: Vec<(String, Arc<dyn Provider>)> = self
            .providers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|(id, _)| self.is_provider_allowed(id))
            .map(|(k, v)| (k.clone(), Arc::clone(v)))
            .collect();
        let mut all_models = Vec::new();
        for (id, provider) in providers {
            let models = self
                .catalog_cache
                .get_models_for_provider(&id, &provider)
                .await;
            all_models.extend(models);
        }
        self.prepare_catalog(&mut all_models);
        all_models
    }

    /// [`Self::list_all_models`] without waiting on the network, for a request
    /// with a client deadline: each provider contributes what is already known
    /// (cache, disk, static fallback) and a stale or never-fetched one is
    /// refreshed in the background, at most one fetch per provider. The
    /// waiters resolve as those refreshes end; a slow provider delays no one.
    pub fn list_models_nowait(&self) -> (Vec<ModelInfo>, Vec<tokio::sync::futures::OwnedNotified>) {
        let providers: Vec<(String, Arc<dyn Provider>)> = self
            .providers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|(id, _)| self.is_provider_allowed(id))
            .map(|(k, v)| (k.clone(), Arc::clone(v)))
            .collect();
        let mut all_models = Vec::new();
        let mut waiters = Vec::new();
        for (id, provider) in providers {
            let (models, waiter) = self.catalog_cache.models_nowait(&id, &provider);
            all_models.extend(models);
            waiters.extend(waiter);
        }
        self.prepare_catalog(&mut all_models);
        (all_models, waiters)
    }

    /// Whether an allowed HTTP provider has no list at all yet (nothing in memory or
    /// on disk) while its first fetch is running: a `ListModels` answer now would
    /// omit it, so the handler gives that fetch a moment to land. A cold provider
    /// whose fetch failed (back-off, nothing in flight) does not count, and
    /// neither does a loop transport (its list spawns a CLI). Call after
    /// [`Self::list_models_nowait`], which loads the disk copies.
    pub fn has_cold_catalog_in_flight(&self) -> bool {
        let ids: Vec<String> = self
            .providers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|(id, p)| self.is_provider_allowed(id) && p.loop_transport().is_none())
            .map(|(id, _)| id.clone())
            .collect();
        ids.iter().any(|id| {
            self.catalog_cache.get_cached_models(id).is_none()
                && self.catalog_cache.refresh_in_flight(id).is_some()
        })
    }

    /// Force-refresh every allowed provider's catalog alongside the reference catalog,
    /// filtered by `[provider] allowed_models`.
    pub async fn refresh_all_models(&self) -> Vec<ModelInfo> {
        let reference = self.reference();
        let cache = self.catalog_cache();
        let providers: Vec<(String, Arc<dyn Provider>)> = self
            .providers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|(id, _)| self.is_provider_allowed(id))
            .map(|(k, v)| (k.clone(), Arc::clone(v)))
            .collect();
        let ((), (), mut models) =
            tokio::join!(reference.refresh(), self.promos.refresh(), async {
                // Concurrent: the reply waits for the slowest provider (bounded by
                // the refresh timeout), not for their sum.
                let lists = futures::future::join_all(
                    providers
                        .iter()
                        .map(|(id, provider)| cache.force_refresh(id, provider)),
                )
                .await;
                lists.into_iter().flatten().collect::<Vec<_>>()
            });
        self.prepare_catalog(&mut models);
        models
    }

    /// Apply global visibility at the source, including for remote clients
    /// whose local config need not match this daemon's.
    pub(super) fn prepare_catalog(&self, models: &mut Vec<ModelInfo>) {
        self.filter_allowed_models(models);
        self.enrich_models(models);
        if self.zdr_only() {
            models.retain(|model| model.privacy.zdr == Some(true));
        }
    }

    /// Fill what the providers' catalogs left unknown from the reference
    /// catalog in memory (intelligence and speed it does not score from the
    /// bundled table, [`crate::reference::metrics`]), and resolve each row's context window the way
    /// [`Self::context_window`] does. Provider-stated values and
    /// `providers.toml` pins win; see [`crate::reference::enrich`].
    pub fn enrich_models(&self, models: &mut [ModelInfo]) {
        self.promos.apply(models);
        let index = self.reference.snapshot();
        let configs = self.configs.read().unwrap_or_else(|p| p.into_inner());
        let pricing = self.pricing.read().unwrap_or_else(|p| p.into_inner());
        // Classifying a custom endpoint can scan the plan table. Do that once
        // per provider, not once per model.
        let mut sources = BTreeMap::new();
        for model in models.iter_mut() {
            let (source, policy) = {
                let provider = model.route.provider.as_str();
                let cfg = configs.get(provider);
                if let Some(price) = pricing.get(&model.route.model) {
                    model.pricing = Some(*price);
                    model.price_kind = PriceKind::Api;
                }
                if let Some(&known) = sources.get(provider) {
                    known
                } else {
                    let source = index.as_ref().map_or(PriceSource::None, |index| {
                        PriceSource::of(provider, cfg.map(|c| c.base_url.as_str()), index)
                    });
                    let handle = self.get(provider);
                    let policy = self.zdr_facts(provider, cfg, handle.as_deref()).policy();
                    sources.insert(provider.to_owned(), (source, policy));
                    (source, policy)
                }
            };
            let cfg = configs.get(model.route.provider.as_str());
            if let Some(index) = &index {
                let pins = Pins::of(cfg, &model.route.model);
                crate::reference::enrich::enrich(model, index, source, pins);
            }
            crate::reference::metrics::fill(model);
            model.context_window = crate::reference::enrich::context_window(
                model.context_window,
                index.as_deref(),
                cfg.and_then(|c| c.context_window),
                &model.route.model,
            );
            let entry = cfg.and_then(|c| c.models.iter().find(|m| m.id == model.route.model));
            if model.supports_reasoning
                && model.supported_efforts.is_none()
                && entry.is_none_or(|m| m.efforts.is_none())
            {
                // The ladder this endpoint's own 400 named earlier.
                model.supported_efforts =
                    crate::learned_efforts::global().get(&model.route.provider, &model.route.model);
            }
            model.privacy.zdr = policy.resolve(entry.and_then(|m| m.zdr), model.privacy.zdr);
            if let Some(handle) = self.get(&model.route.provider) {
                model.supports_effort_updates = handle.supports_effort_updates(&model.route.model);
            }
        }
        self.measured.apply(models);
        crate::tier::assign(models, |route| {
            configs
                .get(&route.provider)?
                .models
                .iter()
                .find(|m| m.id == route.model)?
                .tier
        });
    }

    /// One route, without fetching or rating the provider's whole list. Keep the
    /// origin alongside the rate: a plan's reference price is not a bill.
    pub fn route_pricing(&self, route: &ModelRoute) -> Option<(PriceKind, Pricing)> {
        let mut info = self.get(&route.provider)?.model_info(&route.model);
        if info.pricing.is_none()
            && let Some(stated) = self
                .catalog_cache
                .stated_model(&route.provider, &route.model)
        {
            info = stated;
        }
        if info.pricing.is_none()
            && let Some(index) = self.reference.snapshot()
        {
            let configs = self.configs.read().unwrap_or_else(|p| p.into_inner());
            let cfg = configs.get(&route.provider);
            let source = PriceSource::of(&route.provider, cfg.map(|c| c.base_url.as_str()), &index);
            crate::reference::enrich::enrich(
                &mut info,
                &index,
                source,
                Pins::of(cfg, &route.model),
            );
        }
        Some((info.price_kind, info.pricing?))
    }

    /// Supported reasoning effort levels for `route`, read from memory only
    /// (provider static `model_info`, cached `/models` entry, reference catalog,
    /// and learned 400 ladders). Returns `Some(vec![])` when the model has no
    /// reasoning control, or `None` when no source restricts its ladder.
    pub fn route_supported_efforts(
        &self,
        route: &ModelRoute,
    ) -> Option<Vec<pled_harness_types::Effort>> {
        let mut info = self.get(&route.provider)?.model_info(&route.model);
        let configs = self.configs.read().unwrap_or_else(|p| p.into_inner());
        let cfg = configs.get(&route.provider);
        let entry = cfg.and_then(|c| c.models.iter().find(|m| m.id == route.model));

        if info.supported_efforts.is_none()
            && let Some(stated) = self
                .catalog_cache
                .stated_model(&route.provider, &route.model)
        {
            if !stated.supports_reasoning {
                info.supports_reasoning = false;
            }
            if stated.supported_efforts.is_some() {
                info.supported_efforts = stated.supported_efforts;
            }
        }
        if info.supports_reasoning
            && info.supported_efforts.is_none()
            && let Some(index) = self.reference.snapshot()
        {
            let source = PriceSource::of(&route.provider, cfg.map(|c| c.base_url.as_str()), &index);
            crate::reference::enrich::enrich(
                &mut info,
                &index,
                source,
                Pins::of(cfg, &route.model),
            );
        }
        if info.supports_reasoning
            && info.supported_efforts.is_none()
            && entry.is_none_or(|m| m.efforts.is_none())
        {
            info.supported_efforts =
                crate::learned_efforts::global().get(&route.provider, &route.model);
        }
        if !info.supports_reasoning {
            Some(Vec::new())
        } else {
            info.supported_efforts
        }
    }

    /// A refusal on this endpoint is stronger evidence than the advertised
    /// window. Keep the smaller limit until the provider is replaced.
    pub fn limit_context_window(&self, route: &ModelRoute, limit: u32) {
        if limit > 0 && self.context_window(route).is_none_or(|known| limit < known) {
            self.measured.limit_window(route, limit);
            self.tiers.clear();
        }
    }

    /// Record a live context window reported by the serving transport (for
    /// example ACP `usage_update.size`). Overrides missing or stale catalog
    /// metadata in memory until the provider is replaced; any smaller rejection
    /// limit recorded via [`Self::limit_context_window`] still caps it.
    pub fn observe_context_window(&self, route: &ModelRoute, window: u32) {
        if window == 0 || self.measured.reported_window(route) == Some(window) {
            return;
        }
        self.measured.report_window(route, window);
        self.tiers.clear();
    }

    /// The context window `route` runs with, `None` when nothing knows it
    /// (the caller falls back to `[context].default_context_window`). The
    /// same precedence as the picker's rows ([`Self::enrich_models`]), read
    /// from memory only: the provider's per-model pin, its cached `/models`
    /// row, the reference catalog, the provider-wide `context_window`.
    pub fn context_window(&self, route: &ModelRoute) -> Option<u32> {
        let stated = self
            .get(&route.provider)
            .and_then(|p| p.model_info(&route.model).context_window)
            .or_else(|| {
                self.catalog_cache
                    .stated_context_window(&route.provider, &route.model)
            });
        let provider_wide = self
            .configs
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(&route.provider)
            .and_then(|c| c.context_window);
        let catalog = crate::reference::enrich::context_window(
            stated,
            self.reference.snapshot().as_deref(),
            provider_wide,
            &route.model,
        );
        self.measured.window(route, catalog)
    }
}
