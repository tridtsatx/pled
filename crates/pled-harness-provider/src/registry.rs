//! `ProviderRegistry`: `provider/model` routes → provider instances.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use pled_harness_transport::{EvictObserver, LoopTransport};
use pled_harness_types::{ModelRoute, Pricing, ProviderConfig, ProviderDefaults, TransportsConfig};

use crate::catalog_cache::{
    CatalogCache, DEFAULT_CATALOG_TTL_SECS, DEFAULT_MAX_MODELS_PER_PROVIDER,
};
use crate::reference::ReferenceCatalog;
use crate::registry_cache::TokenCache;
use crate::{Provider, ProviderError};

pub use crate::dialect::{DialectFactory, known_dialects};
pub use credentials::{
    CredentialsSaved, ResolvedCredential, TokenRefresher, resolve_provider_credential,
};
pub use media_routing::MediaRouteTarget;
pub use reload::ReloadReport;
pub use routing::resolve_default_route;
pub(crate) use setup::opencode_config;
pub use setup::{synthesize_builtin_providers, synthesize_opencode};
pub use stt_routing::SttRoute;

mod catalog;
mod credentials;
mod media_routing;
mod mock_script;
mod reload;
mod routing;
mod setup;
mod stt_routing;

#[cfg(test)]
#[path = "registry_tests.rs"]
mod registry_tests;

#[cfg(test)]
#[path = "declarative_tests.rs"]
mod declarative_tests;

#[cfg(test)]
#[path = "registry_prefetch_tests.rs"]
mod registry_prefetch_tests;

#[cfg(test)]
#[path = "registry_zdr_tests.rs"]
mod registry_zdr_tests;

#[derive(Clone)]
pub struct ProviderRegistry {
    providers: Arc<RwLock<BTreeMap<String, Arc<dyn Provider>>>>,
    default_route: Arc<RwLock<Option<ModelRoute>>>,
    catalog_cache: Arc<CatalogCache>,
    configs: Arc<RwLock<BTreeMap<String, ProviderConfig>>>,
    defaults: Arc<RwLock<ProviderDefaults>>,
    pricing: Arc<RwLock<BTreeMap<String, Pricing>>>,
    store_providers: Arc<RwLock<BTreeMap<String, String>>>,
    /// Credential file the store providers came from, so a refresh reads and writes
    /// the same file the registry was built from rather than a global default.
    auth_path: Option<std::path::PathBuf>,
    token_refresher: Option<TokenRefresher>,
    /// Resolved store credentials with their expiry; see `registry_cache` for the cap,
    /// invalidation and ownership rules. Seeded when providers are built from a store.
    /// (Per-account admission control is process-wide, see `governor::governor_for`.)
    token_cache: Arc<TokenCache>,
    /// Ids registered by the host rather than by config (`insert`), which a
    /// [`ProviderRegistry::reload`] must not drop: they exist in no config file,
    /// so "absent from the config" says nothing about whether they are still
    /// wanted. See [`ProviderRegistry::insert`].
    pinned: Arc<RwLock<BTreeSet<String>>>,
    /// What models.dev knows about the models the providers list; fills what
    /// their catalogs leave out (see [`crate::reference`]). Disabled until the
    /// daemon enables it.
    reference: Arc<ReferenceCatalog>,
    /// See [`CredentialsSaved`]; shared by the registry's clones.
    credentials_saved: Arc<RwLock<Option<CredentialsSaved>>>,
    /// Last applied `[transports]` config for loop-transport reload diffing.
    transports_config: Arc<RwLock<TransportsConfig>>,
    /// Runtime directory root for loop-transport scratch files (e.g. Claude CLI).
    transport_runtime_dir: Arc<RwLock<PathBuf>>,
    /// Data directory root for loop-transport managed files (e.g. Antigravity workspace).
    transport_data_dir: Arc<RwLock<PathBuf>>,
    /// Observer notified when a loop transport evicts an idle CLI subprocess.
    transport_evicted: Arc<RwLock<Option<EvictObserver>>>,
    /// Output speeds measured per model; see [`crate::measured`].
    measured: Arc<crate::measured::MeasuredSpeeds>,
    /// What real traffic taught about each route's prompt cache; see [`crate::cache_board`].
    cache_board: Arc<crate::cache_board::CacheBoard>,
    /// Daily discount windows the model lists carry; see [`crate::promo`].
    promos: Arc<crate::promo::PromoBoard>,
    /// `privacy.zdr_only`: [`ProviderRegistry::resolve`] refuses a route that is
    /// not known to be zero-data-retention.
    zdr_only: Arc<AtomicBool>,
    /// Built by [`ProviderRegistry::offline`]: holds only what was inserted and never builds a
    /// provider from the config, so [`ProviderRegistry::reload`] changes nothing.
    offline: bool,
    /// [`ProviderRegistry::model_tier`] answers; see `registry_tiers` for cap and invalidation.
    tiers: Arc<crate::registry_tiers::TierCache>,
}

impl ProviderRegistry {
    pub fn empty() -> Self {
        let paths = pled_harness_config::Paths::discover();
        Self {
            providers: Arc::new(RwLock::new(BTreeMap::new())),
            default_route: Arc::new(RwLock::new(None)),
            catalog_cache: Arc::new(CatalogCache::new(
                None,
                DEFAULT_CATALOG_TTL_SECS,
                DEFAULT_MAX_MODELS_PER_PROVIDER,
            )),
            configs: Arc::new(RwLock::new(BTreeMap::new())),
            defaults: Arc::new(RwLock::new(ProviderDefaults::default())),
            pricing: Arc::new(RwLock::new(BTreeMap::new())),
            store_providers: Arc::new(RwLock::new(BTreeMap::new())),
            auth_path: None,
            token_refresher: None,
            token_cache: Arc::new(TokenCache::default()),
            pinned: Arc::new(RwLock::new(BTreeSet::new())),
            reference: Arc::new(ReferenceCatalog::default()),
            credentials_saved: Arc::new(RwLock::new(None)),
            transports_config: Arc::new(RwLock::new(TransportsConfig::default())),
            transport_runtime_dir: Arc::new(RwLock::new(paths.runtime_dir)),
            transport_data_dir: Arc::new(RwLock::new(paths.data_dir)),
            transport_evicted: Arc::new(RwLock::new(None)),
            measured: Arc::default(),
            cache_board: Arc::default(),
            promos: Arc::default(),
            zdr_only: Arc::default(),
            offline: false,
            tiers: Arc::default(),
        }
    }

    /// A registry for runs that must not reach the network (the daemon's mock mode): nothing
    /// is built from the config, not even the keyless builtins (OpenCode Zen) or the loop
    /// transports, now or on any later [`reload`](Self::reload) (the daemon reloads on every
    /// attach). Only providers handed to [`insert`](Self::insert) are in it.
    pub fn offline() -> Self {
        Self {
            offline: true,
            ..Self::empty()
        }
    }

    /// Register a provider the host owns rather than one the config declares —
    /// a mock in tests and smoke mode, or a process-local shim. The entry is
    /// *pinned*: a later [`ProviderRegistry::reload`] leaves it alone, because
    /// the config it is absent from is not evidence that it went away.
    ///
    /// A config entry of the same id still wins on the next reload: the reload
    /// rebuilds from config and unpins, so an explicit declaration takes over
    /// the shim it shadows.
    pub fn insert(&mut self, provider: Arc<dyn Provider>) {
        self.insert_unpinned(provider.clone());
        self.pin(provider.id());
    }

    /// Store a provider without pinning it — the config-driven path, where the
    /// entry's presence in the config is what decides its lifetime. `insert`
    /// pins; this does not, and only the config path may use it.
    fn insert_unpinned(&self, provider: Arc<dyn Provider>) {
        self.measured.forget_windows(provider.id());
        self.providers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .insert(provider.id().to_string(), provider);
    }

    fn pin(&self, id: &str) {
        self.pinned
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .insert(id.to_string());
    }

    fn unpin(&self, id: &str) {
        self.pinned
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .remove(id);
    }

    /// Whether `id` was registered by the host and so survives a reload.
    fn is_pinned(&self, id: &str) -> bool {
        self.pinned
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .contains(id)
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn Provider>> {
        self.providers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(id)
            .cloned()
    }

    pub fn ids(&self) -> Vec<String> {
        self.providers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .keys()
            .cloned()
            .collect()
    }

    /// Install an observer invoked whenever a loop transport evicts an idle CLI
    /// subprocess to stay under its `max_live` cap. Shared across clones and reloads.
    pub fn on_transport_evicted(&self, listener: EvictObserver) {
        *self
            .transport_evicted
            .write()
            .unwrap_or_else(|p| p.into_inner()) = Some(listener);
    }

    /// Forward an eviction notice to the installed [`Self::on_transport_evicted`] observer.
    pub fn notify_transport_evicted(&self, notice: pled_harness_transport::EvictNotice) {
        let listener = self
            .transport_evicted
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some(cb) = listener {
            cb(notice);
        }
    }

    /// Every registered provider backed by a [`LoopTransport`], in provider-id order.
    pub fn loop_transports(&self) -> Vec<(String, Arc<dyn LoopTransport>)> {
        self.providers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter_map(|(id, p)| p.loop_transport().map(|t| (id.clone(), t)))
            .collect()
    }

    /// `[provider.codex]` as of the last config load. Read through the registry rather
    /// than a session's own copy of the config, so a running session sees a change at
    /// its next turn.
    pub fn codex_config(&self) -> pled_harness_types::CodexConfig {
        self.defaults
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .codex
            .clone()
    }

    fn set_zdr_only(&self, on: bool) {
        self.zdr_only.store(on, Ordering::Relaxed);
    }

    /// The live global restriction, also for sessions opened before a reload.
    pub fn zdr_only(&self) -> bool {
        self.zdr_only.load(Ordering::Relaxed)
    }

    /// Whether `route` is known to retain nothing; `None` when nothing says.
    /// What the provider's cached `/models` row states, else the provider's own
    /// answer for the model, then the pins and flags of [`crate::zdr`].
    pub fn route_zdr(&self, route: &ModelRoute) -> Option<bool> {
        let configs = self.configs.read().unwrap_or_else(|p| p.into_inner());
        let cfg = configs.get(&route.provider);
        let provider = self.get(&route.provider);
        let mut info = self
            .catalog_cache
            .stated_model(&route.provider, &route.model)
            .or_else(|| provider.as_ref().map(|p| p.model_info(&route.model)))
            .unwrap_or_default();
        let pinned = cfg
            .and_then(|c| c.models.iter().find(|m| m.id == route.model))
            .and_then(|m| m.zdr);
        crate::zdr::apply(
            &mut info,
            &self.zdr_facts(&route.provider, cfg, provider.as_deref()),
            pinned,
        );
        info.privacy.zdr
    }

    fn zdr_facts<'a>(
        &self,
        id: &'a str,
        cfg: Option<&'a ProviderConfig>,
        provider: Option<&dyn Provider>,
    ) -> crate::zdr::ProviderFacts<'a> {
        crate::zdr::ProviderFacts {
            id,
            dialect: cfg
                .map(ProviderConfig::effective_dialect)
                .unwrap_or_default(),
            base_url: cfg.map_or("", |c| c.base_url.as_str()),
            manual: cfg.and_then(|c| c.zdr),
            loop_transport: provider.is_some_and(|p| p.loop_transport().is_some()),
            zdr_only: self.zdr_only(),
        }
    }

    /// `privacy.zdr_only`: refuse a route that is not known to be ZDR (an
    /// unknown policy counts as not ZDR).
    pub fn check_zdr(&self, route: &ModelRoute) -> Result<(), ProviderError> {
        if !self.zdr_only() || self.route_zdr(route) == Some(true) {
            return Ok(());
        }
        Err(ProviderError::Config(format!(
            "zdr_blocked: {route} is not known to be zero-data-retention and privacy.zdr_only is on"
        )))
    }
}
