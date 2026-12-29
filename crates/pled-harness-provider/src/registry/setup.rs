//! Build configured and built-in providers, including changes to stored logins.

use std::collections::BTreeMap;
use std::sync::Arc;

use pled_harness_auth::store::AuthStore;
use pled_harness_types::{Config, ProviderConfig, ProviderDialect, ProviderKind};

use super::routing::resolve_default_route_with;
use super::{ProviderRegistry, ResolvedCredential, resolve_provider_credential};
use crate::ProviderError;
use crate::catalog_cache::{CatalogCache, DEFAULT_MAX_MODELS_PER_PROVIDER};
use crate::dialect::{DialectContext, base_url_optional, build_transport};

/// Synthesize built-in provider entries so `/login moonshot` or `OPENROUTER_API_KEY` work
/// with an empty config.toml.
///
/// A builtin (see [`crate::builtin`]) is added when the config has no entry of that id and
/// the store holds a login for it or its API-key environment variable is set. (A config
/// entry of a builtin id without a `base_url` was already merged with the builtin by
/// [`crate::builtin_overlay::apply_builtin_overlays`].) Local
/// servers (Ollama, LM Studio) are added only once logged in. `devin` takes its base URL
/// from the account's `extra["api_server_url"]`. The OpenCode Zen free tier (`opencode`,
/// see [`synthesize_opencode`]) is always added.
pub fn synthesize_builtin_providers(
    providers: &mut BTreeMap<String, ProviderConfig>,
    store: &AuthStore,
) {
    // OpenCode Zen free tier — always available, no credentials required.
    synthesize_opencode(providers);
    for builtin in crate::builtin::builtin_providers() {
        if providers.contains_key(builtin.id) {
            continue;
        }
        if store.get(builtin.id).is_some() || builtin.env_key().is_some() {
            providers.insert(builtin.id.to_string(), builtin.to_config());
        }
    }

    if !providers.contains_key("devin")
        && let Some(acc) = store.get("devin")
    {
        let base_url = acc
            .extra
            .get("api_server_url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        providers.insert(
            "devin".to_string(),
            ProviderConfig {
                kind: ProviderKind::Devin,
                base_url,
                catalog: true,
                ..ProviderConfig::default()
            },
        );
    }
}

/// Inject the OpenCode Zen free-tier provider unconditionally.
///
/// The free tier uses `api_key = "public"`; the opencode client/session/request
/// headers are added per request by the OpenAI-compatible transport.
/// No credentials are needed; this runs even without an AuthStore.
pub fn synthesize_opencode(providers: &mut BTreeMap<String, ProviderConfig>) {
    if providers.contains_key("opencode") {
        return;
    }
    providers.insert("opencode".to_string(), opencode_config());
}

/// The OpenCode Zen free-tier entry.
pub(crate) fn opencode_config() -> ProviderConfig {
    ProviderConfig {
        kind: ProviderKind::OpenCode,
        base_url: crate::opencode::OPENCODE_ZEN_BASE_URL.to_string(),
        catalog: false, // catalog fetched via opencode::fetch_free_models, not /models
        api_key: Some("public".to_string()),
        ..ProviderConfig::default()
    }
}

impl ProviderRegistry {
    /// Build providers from config and resolved API keys, consulting `AuthStore::load()` if present.
    pub fn from_config(
        cfg: &Config,
        api_keys: &BTreeMap<String, Option<String>>,
    ) -> Result<Self, ProviderError> {
        let store = match AuthStore::load() {
            Ok(store) => Some(store),
            Err(err) => {
                log::warn!("failed to load auth store: {err}");
                None
            }
        };
        Self::from_config_with_store(cfg, api_keys, store.as_ref())
    }

    /// Build providers from config, resolved API keys, and an optional credential store.
    pub fn from_config_with_store(
        cfg: &Config,
        api_keys: &BTreeMap<String, Option<String>>,
        store: Option<&AuthStore>,
    ) -> Result<Self, ProviderError> {
        let paths = pled_harness_config::Paths::discover();
        Self::from_config_with_paths(cfg, api_keys, store, &paths)
    }

    /// Build providers from config, resolved API keys, and explicit [`pled_harness_config::Paths`],
    /// loading the auth store from `paths.auth_file()`.
    pub fn from_config_at_paths(
        cfg: &Config,
        api_keys: &BTreeMap<String, Option<String>>,
        paths: &pled_harness_config::Paths,
    ) -> Result<Self, ProviderError> {
        let store = match AuthStore::load_from(paths.auth_file()) {
            Ok(store) => Some(store),
            Err(err) => {
                log::warn!(
                    "failed to load auth store at {}: {err}",
                    paths.auth_file().display()
                );
                None
            }
        };
        Self::from_config_with_paths(cfg, api_keys, store.as_ref(), paths)
    }

    /// Build providers from config, resolved API keys, an optional credential store,
    /// and explicit filesystem [`pled_harness_config::Paths`] (for catalog cache and loop transports).
    pub fn from_config_with_paths(
        cfg: &Config,
        api_keys: &BTreeMap<String, Option<String>>,
        store: Option<&AuthStore>,
        paths: &pled_harness_config::Paths,
    ) -> Result<Self, ProviderError> {
        let mut registry = Self::empty();
        let cache_path = paths.catalog_cache_file();
        registry.catalog_cache = Arc::new(CatalogCache::new(
            Some(cache_path),
            cfg.provider.catalog_ttl_secs,
            DEFAULT_MAX_MODELS_PER_PROVIDER,
        ));
        *registry
            .transport_runtime_dir
            .write()
            .unwrap_or_else(|p| p.into_inner()) = paths.runtime_dir.clone();
        *registry
            .transport_data_dir
            .write()
            .unwrap_or_else(|p| p.into_inner()) = paths.data_dir.clone();

        let mut all_providers = cfg.providers.clone();
        let overlays = crate::builtin_overlay::apply_builtin_overlays(&mut all_providers, store);
        // An overlay on a builtin is skipped like a synthesized builtin when it cannot be built.
        let user_defined = |id: &str| cfg.providers.contains_key(id) && !overlays.contains(id);
        // OpenCode Zen free tier is always available (no credentials needed).
        synthesize_opencode(&mut all_providers);
        if let Some(store) = store {
            registry.auth_path = Some(store.path().to_path_buf());
            synthesize_builtin_providers(&mut all_providers, store);
        }

        let mut store_providers = BTreeMap::new();
        let mut configs = BTreeMap::new();

        for (id, mut pcfg) in all_providers {
            let credential = resolve_provider_credential(&id, &pcfg, api_keys, store);

            // Devin api_server_url from extra if base_url is empty
            if pcfg.effective_dialect() == ProviderDialect::Devin
                && pcfg.base_url.trim().is_empty()
                && let ResolvedCredential::StoreOAuth(acc) = &credential
                && let Some(url) = acc.extra.get("api_server_url").and_then(|v| v.as_str())
            {
                pcfg.base_url = url.to_string();
            }

            if pcfg.base_url.trim().is_empty() && !base_url_optional(pcfg.effective_dialect()) {
                if user_defined(&id) {
                    return Err(ProviderError::Config(format!(
                        "provider '{id}' has empty base_url"
                    )));
                }
                // A builtin whose account carries no endpoint (yet).
                log::debug!("provider '{id}' skipped: no base_url");
                continue;
            }

            if let ResolvedCredential::StoreOAuth(acc) = &credential {
                store_providers.insert(id.clone(), acc.access.clone());
                registry.token_cache.put(&id, &acc.access, acc.expires_at);
            }

            configs.insert(id.clone(), pcfg.clone());

            let ctx = DialectContext {
                defaults: cfg.provider.clone(),
                pricing: cfg.pricing.clone(),
                reference: registry.reference(),
                zdr_only: Arc::clone(&registry.zdr_only),
            };
            match build_transport(&id, &pcfg, &ctx, &credential) {
                Ok(provider) => {
                    registry.insert_unpinned(provider);
                }
                Err(e) => {
                    // Guarded Devin: if explicitly configured, return error; if synthesized, skip
                    if user_defined(&id) {
                        return Err(e);
                    }
                }
            }
        }

        // Loop transports (`claude-sub`, `antigravity`) are always registered;
        // their auth status reports whether each CLI is installed and signed in.
        registry.insert_unpinned(crate::registry_transports::build_claude_provider(
            &cfg.transports.claude,
            paths.runtime_dir.clone(),
            Arc::clone(&registry.transport_evicted),
        ));
        registry.insert_unpinned(crate::registry_transports::build_antigravity_provider(
            &cfg.transports.antigravity,
            paths.data_dir.clone(),
            Arc::clone(&registry.transport_evicted),
        ));
        *registry
            .transports_config
            .write()
            .unwrap_or_else(|p| p.into_inner()) = cfg.transports.clone();

        *registry.configs.write().unwrap_or_else(|p| p.into_inner()) = configs;
        *registry
            .store_providers
            .write()
            .unwrap_or_else(|p| p.into_inner()) = store_providers;
        *registry.defaults.write().unwrap_or_else(|p| p.into_inner()) = cfg.provider.clone();
        registry.set_zdr_only(cfg.privacy.zdr_only);
        *registry.pricing.write().unwrap_or_else(|p| p.into_inner()) = cfg.pricing.clone();
        let live_ids = registry.ids();
        registry.set_default_route(resolve_default_route_with(
            cfg,
            live_ids.iter().map(String::as_str),
        ));
        Ok(registry)
    }

    pub fn rebuild_provider_from_store(
        &self,
        id: &str,
        store: &AuthStore,
    ) -> Result<(), ProviderError> {
        let mut configs = self.configs.write().unwrap_or_else(|p| p.into_inner());
        if !configs.contains_key(id) && store.get(id).is_some() {
            synthesize_builtin_providers(&mut configs, store);
        }

        let Some(mut pcfg) = configs.get(id).cloned() else {
            self.providers
                .write()
                .unwrap_or_else(|p| p.into_inner())
                .remove(id);
            self.store_providers
                .write()
                .unwrap_or_else(|p| p.into_inner())
                .remove(id);
            self.token_cache.remove(id);
            return Ok(());
        };

        let defaults = self
            .defaults
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let pricing = self
            .pricing
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();

        let credential = resolve_provider_credential(id, &pcfg, &BTreeMap::new(), Some(store));
        if let ResolvedCredential::StoreOAuth(acc) = &credential {
            if pcfg.effective_dialect() == ProviderDialect::Devin
                && pcfg.base_url.trim().is_empty()
                && let Some(url) = acc.extra.get("api_server_url").and_then(|v| v.as_str())
            {
                pcfg.base_url = url.to_string();
            }
            self.store_providers
                .write()
                .unwrap_or_else(|p| p.into_inner())
                .insert(id.to_string(), acc.access.clone());
            self.token_cache.put(id, &acc.access, acc.expires_at);
        } else {
            self.store_providers
                .write()
                .unwrap_or_else(|p| p.into_inner())
                .remove(id);
            self.token_cache.remove(id);
            // A synthesized builtin whose login is gone (and with no env key) disappears;
            // a config-defined entry stays even if it is merely unauthenticated.
            let synthesized = id == "devin"
                || crate::builtin::find_builtin(id).is_some_and(|b| b.to_config() == pcfg);
            if synthesized
                && store.accounts(id).is_empty()
                && matches!(credential, ResolvedCredential::None)
            {
                configs.remove(id);
                self.providers
                    .write()
                    .unwrap_or_else(|p| p.into_inner())
                    .remove(id);
                return Ok(());
            }
        }

        let ctx = DialectContext {
            defaults,
            pricing,
            reference: self.reference(),
            zdr_only: Arc::clone(&self.zdr_only),
        };
        match build_transport(id, &pcfg, &ctx, &credential) {
            Ok(provider) => {
                self.providers
                    .write()
                    .unwrap_or_else(|p| p.into_inner())
                    .insert(id.to_string(), provider);
                configs.insert(id.to_string(), pcfg);
                Ok(())
            }
            Err(e) => {
                if pcfg.effective_dialect() == ProviderDialect::Devin {
                    Ok(())
                } else {
                    Err(e)
                }
            }
        }
    }
}
