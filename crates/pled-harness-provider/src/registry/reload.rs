//! Apply configuration changes in place and report which providers changed.

use std::collections::BTreeMap;
use std::sync::Arc;

use pled_harness_auth::store::AuthStore;
use pled_harness_types::{Config, ModelRoute, ProviderDialect};

use super::routing::resolve_default_route_with;
use super::{
    ProviderRegistry, ResolvedCredential, resolve_provider_credential,
    synthesize_builtin_providers, synthesize_opencode,
};
use crate::ProviderError;
use crate::dialect::{DialectContext, build_transport};

/// The reported effect of a [`ProviderRegistry::reload`], so a caller can log
/// or surface what a config write actually changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReloadReport {
    /// Providers whose entry changed, so their transport was rebuilt.
    pub rebuilt: Vec<String>,
    /// Providers that appeared in the config.
    pub added: Vec<String>,
    /// Providers dropped from the registry because the config no longer has
    /// them.
    pub removed: Vec<String>,
    /// Providers left untouched (identical entry, same credential).
    pub unchanged: Vec<String>,
}

impl ReloadReport {
    pub fn is_noop(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.rebuilt.is_empty()
    }

    /// One line for the log; empty when nothing changed.
    pub fn summary(&self) -> String {
        if self.is_noop() {
            return String::new();
        }
        let mut parts = Vec::new();
        for (label, ids) in [
            ("added", &self.added),
            ("rebuilt", &self.rebuilt),
            ("removed", &self.removed),
        ] {
            if !ids.is_empty() {
                parts.push(format!("{label}: {}", ids.join(", ")));
            }
        }
        parts.join("; ")
    }
}

impl ProviderRegistry {
    /// Apply a new config in place: rebuild the providers whose entry changed,
    /// add the new ones, drop the ones that are gone, and report what moved.
    ///
    /// The in-flight turn is not disturbed. A session already holding
    /// `Arc<dyn Provider>` for a removed provider keeps that instance until it
    /// finishes, and only *new* `get` calls see the new world — the same
    /// guarantee that lets a `Codex` token refresh swap a transport underneath
    /// a running turn. Swapping the whole registry instead would silently
    /// change the provider mid-conversation, and would also throw away the
    /// shared [`CatalogCache`](crate::catalog_cache::CatalogCache), so every catalog would be refetched.
    ///
    /// A provider that cannot be built does not abort the reload: the rest of
    /// the config still applies, and the error is returned so the caller can
    /// surface it. A single bad entry must not take every other provider down
    /// with it.
    pub fn reload(
        &self,
        cfg: &Config,
        api_keys: &BTreeMap<String, Option<String>>,
        store: Option<&AuthStore>,
    ) -> Result<ReloadReport, ProviderError> {
        if self.offline {
            return Ok(ReloadReport::default());
        }
        let mut all_providers = cfg.providers.clone();
        let overlays = crate::builtin_overlay::apply_builtin_overlays(&mut all_providers, store);
        if let Some(store) = store {
            synthesize_builtin_providers(&mut all_providers, store);
        }
        synthesize_opencode(&mut all_providers);

        let old_configs = self
            .configs
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let old_store_providers = self
            .store_providers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();

        let prices_changed = *self.pricing.read().unwrap_or_else(|p| p.into_inner()) != cfg.pricing;
        // The global `[provider] proxy` is baked into every provider's HTTP client
        // and may change what its `/models` answers, so it rebuilds them all.
        let proxy_changed = self
            .defaults
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .proxy
            != cfg.provider.proxy;
        let ctx = DialectContext {
            defaults: cfg.provider.clone(),
            pricing: cfg.pricing.clone(),
            reference: self.reference(),
            zdr_only: Arc::clone(&self.zdr_only),
        };
        let mut report = ReloadReport::default();
        let mut next_configs = BTreeMap::new();
        let mut next_store_providers = BTreeMap::new();

        for (id, mut pcfg) in all_providers {
            let credential = resolve_provider_credential(&id, &pcfg, api_keys, store);

            if pcfg.effective_dialect() == ProviderDialect::Devin
                && pcfg.base_url.trim().is_empty()
                && let ResolvedCredential::StoreOAuth(acc) = &credential
                && let Some(url) = acc.extra.get("api_server_url").and_then(|v| v.as_str())
            {
                pcfg.base_url = url.to_string();
            }

            if let ResolvedCredential::StoreOAuth(acc) = &credential {
                next_store_providers.insert(id.clone(), acc.access.clone());
                self.token_cache.put(&id, &acc.access, acc.expires_at);
            }
            next_configs.insert(id.clone(), pcfg.clone());

            let unchanged = !prices_changed
                && !proxy_changed
                && old_configs.get(&id) == Some(&pcfg)
                && old_store_providers.get(&id) == next_store_providers.get(&id);
            if unchanged
                && self
                    .providers
                    .read()
                    .unwrap_or_else(|p| p.into_inner())
                    .contains_key(&id)
            {
                // A config entry of this id owns the slot even when it did not
                // change: the pin that protected a host-registered shim no longer
                // applies, so a later reload may drop it if the entry goes away.
                self.unpin(&id);
                report.unchanged.push(id);
                continue;
            }

            match build_transport(&id, &pcfg, &ctx, &credential) {
                Ok(provider) => {
                    // A config entry of this id now owns the slot: the pin that
                    // protected a host-registered shim no longer applies, so a
                    // later reload may drop it again if the entry goes away.
                    self.unpin(&id);
                    self.insert_unpinned(provider);
                    // A changed entry may answer `/models` differently now, and a
                    // new one may shadow an id that was absent. Either way the
                    // cached list belongs to the old config.
                    self.catalog_cache.invalidate(&id);
                    if old_configs.contains_key(&id) {
                        report.rebuilt.push(id);
                    } else {
                        report.added.push(id);
                    }
                }
                Err(e) => {
                    if cfg.providers.contains_key(&id) && !overlays.contains(&id) {
                        return Err(e);
                    }
                    // A synthesized entry that will not build is not a config
                    // error: the account it needs is simply not logged in.
                    report.removed.push(id);
                }
            }
        }

        {
            let old_transports = self
                .transports_config
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            let runtime_dir = self
                .transport_runtime_dir
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            let data_dir = self
                .transport_data_dir
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            crate::registry_transports::reload_loop_transports(
                &old_transports,
                &cfg.transports,
                runtime_dir,
                data_dir,
                Arc::clone(&self.transport_evicted),
                |id| {
                    self.providers
                        .read()
                        .unwrap_or_else(|p| p.into_inner())
                        .contains_key(id)
                },
                |id| self.is_pinned(id),
                |provider| {
                    self.unpin(provider.id());
                    self.insert_unpinned(provider);
                },
                |id| self.catalog_cache.invalidate(id),
                &mut report,
            );
            *self
                .transports_config
                .write()
                .unwrap_or_else(|p| p.into_inner()) = cfg.transports.clone();
        }

        {
            let mut providers = self.providers.write().unwrap_or_else(|p| p.into_inner());
            let gone: Vec<String> = providers
                .keys()
                .filter(|id| {
                    !next_configs.contains_key(*id)
                        && !crate::registry_transports::is_transport_id(id)
                        && !self.is_pinned(id)
                })
                .cloned()
                .collect();
            for id in gone {
                providers.remove(&id);
                self.catalog_cache.invalidate(&id);
                self.token_cache.remove(&id);
                report.removed.push(id);
            }
        }

        report.removed.sort_unstable();
        report.removed.dedup();

        *self.configs.write().unwrap_or_else(|p| p.into_inner()) = next_configs;
        *self
            .store_providers
            .write()
            .unwrap_or_else(|p| p.into_inner()) = next_store_providers;
        *self.defaults.write().unwrap_or_else(|p| p.into_inner()) = cfg.provider.clone();
        self.set_zdr_only(cfg.privacy.zdr_only);
        *self.pricing.write().unwrap_or_else(|p| p.into_inner()) = cfg.pricing.clone();
        // Pins and prices a rating reads may have changed with the entries.
        self.tiers.clear();
        if let Some(current) = self.default_route()
            && !self.is_model_allowed(&current)
        {
            self.set_default_route(None);
        }
        let live_ids = self.ids();
        self.apply_default_route(resolve_default_route_with(
            cfg,
            live_ids.iter().map(String::as_str),
        ));
        Ok(report)
    }

    /// Apply the route a config resolves to, but only when it resolves to
    /// something. A config that names no route must not erase a route the host
    /// installed itself (`PLED_SMOKE` mock, tests): an open session resolves
    /// through the registry first, and a config that simply says nothing about
    /// the default is not a request to drop it.
    fn apply_default_route(&self, resolved: Option<ModelRoute>) {
        if let Some(route) = resolved {
            self.set_default_route(Some(route));
        }
    }
}
