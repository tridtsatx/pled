//! Resolve, refresh and validate provider credentials.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use pled_harness_auth::store::{Account, AuthStore};
use pled_harness_types::{ModelRoute, ProviderConfig};

use super::ProviderRegistry;
use crate::dialect::{DialectContext, build_transport};
use crate::registry_cache::legacy_resolve;
use crate::{Provider, ProviderError};

pub type TokenRefresher = Arc<
    dyn Fn(&str) -> Pin<Box<dyn Future<Output = Result<String, ProviderError>> + Send>>
        + Send
        + Sync,
>;

/// Told the credential file's new contents each time the registry saved a
/// refreshed login into it, so whoever mirrors the stored secrets (the daemon's
/// output redaction) learns a rotated token the moment it exists.
pub type CredentialsSaved = Arc<dyn Fn(&AuthStore) + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub enum ResolvedCredential {
    ConfigApiKey(String),
    EnvApiKey(String),
    StoreOAuth(Account),
    None,
}

impl ResolvedCredential {
    pub fn is_from_store(&self) -> bool {
        matches!(self, Self::StoreOAuth(_))
    }

    pub fn api_key(&self) -> Option<&str> {
        match self {
            Self::ConfigApiKey(k) | Self::EnvApiKey(k) => Some(k.as_str()),
            Self::StoreOAuth(acc) => Some(acc.access.as_str()),
            Self::None => None,
        }
    }
}

/// Resolve credential in precedence order:
/// 1. explicit `api_key` in config
/// 2. `api_key_env` (from pre-resolved `env_keys` or environment)
/// 3. credential store (`pled-harness-auth`)
pub fn resolve_provider_credential(
    id: &str,
    pcfg: &ProviderConfig,
    env_keys: &BTreeMap<String, Option<String>>,
    store: Option<&AuthStore>,
) -> ResolvedCredential {
    // 1. Explicit api_key in config
    if let Some(key) = &pcfg.api_key {
        let trimmed = key.trim();
        if !trimmed.is_empty() {
            return ResolvedCredential::ConfigApiKey(trimmed.to_string());
        }
    }

    // 2. api_key_env: check resolved env_keys first, then std::env::var if env var name configured
    if let Some(env_val) = env_keys.get(id).cloned().flatten() {
        let trimmed = env_val.trim();
        if !trimmed.is_empty() {
            return ResolvedCredential::EnvApiKey(trimmed.to_string());
        }
    }
    if let Some(env_var) = &pcfg.api_key_env
        && let Ok(val) = std::env::var(env_var)
    {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return ResolvedCredential::EnvApiKey(trimmed.to_string());
        }
    }

    // 3. Credential store (pled-harness-auth)
    if let Some(store) = store {
        // Direct id lookup
        if let Some(acc) = store.get(id) {
            return ResolvedCredential::StoreOAuth(acc.clone());
        }
        // Catalog lookup for aliases (e.g. chatgpt -> openai)
        if let Some(desc) = pled_harness_auth::catalog::find(id)
            && let Some(acc) = store.get(desc.id)
        {
            return ResolvedCredential::StoreOAuth(acc.clone());
        }
    }

    ResolvedCredential::None
}

impl ProviderRegistry {
    pub fn set_token_refresher(&mut self, refresher: TokenRefresher) {
        self.token_refresher = Some(refresher);
    }

    /// Replace the [`CredentialsSaved`] listener.
    pub fn on_credentials_saved(&self, listener: CredentialsSaved) {
        *self
            .credentials_saved
            .write()
            .unwrap_or_else(|p| p.into_inner()) = Some(listener);
    }

    fn credentials_saved(&self) -> Option<CredentialsSaved> {
        self.credentials_saved
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// The single-provider half of [`Self::resolve`], with the store-refresh
    /// step. `None` means "this provider cannot serve the route right now", not
    /// an error: a hot reload may have dropped it between turns.
    pub(super) async fn resolve_one(&self, route: &ModelRoute) -> Option<Arc<dyn Provider>> {
        let is_store = {
            let guard = self
                .store_providers
                .read()
                .unwrap_or_else(|p| p.into_inner());
            guard.contains_key(&route.provider)
        };

        if is_store {
            let fresh_token = if let Some(refresher) = &self.token_refresher {
                match refresher(&route.provider).await {
                    Ok(token) => Some(token),
                    Err(e) => {
                        log::warn!("credential refresh for '{}' failed: {e}", route.provider);
                        None
                    }
                }
            } else if legacy_resolve() {
                // Escape hatch: the pre-cache behaviour (read and rewrite per step).
                match self.refresh_from_store_legacy(&route.provider).await {
                    Ok(token) => Some(token),
                    Err(e) => {
                        log::warn!("credentials for '{}' are unusable: {e}", route.provider);
                        None
                    }
                }
            } else {
                // No seam installed: answer from the in-memory cache while the token is
                // outside the refresh window; otherwise one single-flight refresh through
                // the auth crate. A credential that needs no refresh (api key, devin)
                // comes back unchanged and is cached without an expiry.
                let provider_id = route.provider.as_str();
                match self
                    .token_cache
                    .ensure_fresh(provider_id, move || self.refresh_from_store(provider_id))
                    .await
                {
                    Ok(token) => Some(token),
                    Err(e) => {
                        log::warn!("credentials for '{}' are unusable: {e}", route.provider);
                        None
                    }
                }
            };

            if let Some(token) = fresh_token {
                let current_token = {
                    let guard = self
                        .store_providers
                        .read()
                        .unwrap_or_else(|p| p.into_inner());
                    guard.get(&route.provider).cloned()
                };

                if current_token.as_deref() != Some(&token) {
                    let expiry = self.token_cache.expiry(&route.provider);
                    if let Err(e) = self.rebuild_provider_with_token(&route.provider, &token) {
                        log::warn!(
                            "rebuilding provider '{}' with a fresh token failed: {e}",
                            route.provider
                        );
                        return None;
                    }
                    // The rebuild invalidated the entry; re-store the refreshed one.
                    self.token_cache.put(&route.provider, &token, expiry);
                }
            }
        }

        self.get(&route.provider)
    }

    /// Refresh the stored credential of `provider` against the credential file this
    /// registry was built from. Returns the token and its expiry. The file is loaded in
    /// `spawn_blocking`; it is saved (also in `spawn_blocking`) only when the refresh
    /// changed the account, after re-reading it so other providers' or processes' newer
    /// entries are merged rather than overwritten.
    async fn refresh_from_store(&self, provider: &str) -> Result<(String, Option<i64>), String> {
        let Some(path) = self.auth_path.clone() else {
            let token = pled_harness_auth::flows::access_token(provider)
                .await
                .map_err(|e| e.to_string())?;
            // Unknown expiry: never treat as fresh.
            return Ok((token, Some(0)));
        };
        let load_path = path.clone();
        let mut store = tokio::task::spawn_blocking(move || AuthStore::load_from(load_path))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let before = store.get(provider).cloned();
        let token = pled_harness_auth::flows::access_token_in(&mut store, provider)
            .await
            .map_err(|e| e.to_string())?;
        let after = store.get(provider).cloned();
        let expires_at = after.as_ref().and_then(|a| a.expires_at);
        if after != before
            && let Some(account) = after
        {
            let provider = provider.to_string();
            let saved = self.credentials_saved();
            tokio::task::spawn_blocking(move || {
                let mut latest = AuthStore::load_from(&path).unwrap_or(store);
                latest.upsert(&provider, account);
                latest.save().map_err(|e| e.to_string())?;
                if let Some(saved) = saved {
                    saved(&latest);
                }
                Ok::<(), String>(())
            })
            .await
            .map_err(|e| e.to_string())??;
        }
        Ok((token, expires_at))
    }

    /// Pre-cache behaviour, kept behind `PLED_AUTH_LEGACY_RESOLVE=1` for one release.
    async fn refresh_from_store_legacy(&self, provider: &str) -> Result<String, String> {
        match &self.auth_path {
            Some(path) => {
                let mut store = AuthStore::load_from(path).map_err(|e| e.to_string())?;
                let token = pled_harness_auth::flows::access_token_in(&mut store, provider)
                    .await
                    .map_err(|e| e.to_string())?;
                store.save().map_err(|e| e.to_string())?;
                if let Some(saved) = self.credentials_saved() {
                    saved(&store);
                }
                Ok(token)
            }
            None => pled_harness_auth::flows::access_token(provider)
                .await
                .map_err(|e| e.to_string()),
        }
    }

    pub fn rebuild_provider_with_token(
        &self,
        id: &str,
        new_token: &str,
    ) -> Result<(), ProviderError> {
        let pcfg = {
            let configs = self.configs.read().unwrap_or_else(|p| p.into_inner());
            configs.get(id).cloned()
        }
        .ok_or_else(|| ProviderError::Config(format!("provider '{id}' not found in registry")))?;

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

        let account = Account {
            label: format!("{id}-active"),
            kind: "oauth".to_string(),
            access: new_token.to_string(),
            refresh: None,
            expires_at: None,
            email: None,
            extra: serde_json::Map::new(),
        };
        let credential = ResolvedCredential::StoreOAuth(account);
        self.token_cache.remove(id);

        let ctx = DialectContext {
            defaults,
            pricing,
            reference: self.reference(),
            zdr_only: Arc::clone(&self.zdr_only),
        };
        let provider = build_transport(id, &pcfg, &ctx, &credential)?;
        self.providers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .insert(id.to_string(), provider);
        self.store_providers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .insert(id.to_string(), new_token.to_string());
        Ok(())
    }

    /// Probe `key` against `pcfg`'s `/models` catalog endpoint before saving it.
    ///
    /// Returns `Ok(())` immediately when `pcfg.catalog` is `false` (the provider cannot
    /// list models) or if the endpoint responds `405`/`501` (listing models unsupported).
    /// Static `pcfg.models` are cleared on the probe copy so an auth error (`401`/`403`)
    /// is never masked behind builtin fallback models.
    pub async fn validate_api_key(
        &self,
        id: &str,
        pcfg: &ProviderConfig,
        key: &str,
    ) -> Result<(), ProviderError> {
        self.validate_credential(id, pcfg, &ResolvedCredential::ConfigApiKey(key.to_string()))
            .await
    }

    /// Validate a store account (such as a Devin OAuth/session-token account) by
    /// probing `list_models()` with the exact [`ResolvedCredential::StoreOAuth`]
    /// credential that the provider will run with.
    pub async fn validate_account(
        &self,
        id: &str,
        pcfg: &ProviderConfig,
        account: &pled_harness_auth::store::Account,
    ) -> Result<(), ProviderError> {
        self.validate_credential(id, pcfg, &ResolvedCredential::StoreOAuth(account.clone()))
            .await
    }

    async fn validate_credential(
        &self,
        id: &str,
        pcfg: &ProviderConfig,
        credential: &ResolvedCredential,
    ) -> Result<(), ProviderError> {
        if !pcfg.catalog {
            return Ok(());
        }
        let mut probe_cfg = pcfg.clone();
        probe_cfg.models.clear();
        probe_cfg.api_key = None;
        probe_cfg.api_key_env = None;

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
        let ctx = DialectContext {
            defaults,
            pricing,
            reference: self.reference(),
            zdr_only: Arc::clone(&self.zdr_only),
        };
        let provider = build_transport(id, &probe_cfg, &ctx, credential)?;

        match provider.list_models().await {
            Ok(_) => Ok(()),
            Err(ProviderError::Http {
                status: 405 | 501, ..
            }) => Ok(()),
            Err(err) => Err(err),
        }
    }
}
