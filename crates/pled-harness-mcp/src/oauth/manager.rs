//! Stateful coordinator for MCP OAuth tokens, cancellation, logout, and 401 refresh.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pled_harness_auth::store::{AuthStore, mcp_provider_key};
use pled_harness_auth::{AuthError, RefreshState, SingleFlight};
use pled_harness_types::McpServerConfig;
use tokio_util::sync::CancellationToken;

use super::tokens::{
    StoredOAuthToken, account_from_token, refresh_access_token, token_from_account,
    token_needs_refresh, unix_now_secs,
};
use super::url::{WwwAuthenticateChallenge, parse_www_authenticate};
use super::{DEFAULT_ACCOUNT_LABEL, DEFAULT_HTTP_TIMEOUT, DEFAULT_LOGIN_TIMEOUT};
use crate::McpError;

/// Callback invoked to open an authorization URL in the user's browser.
pub type BrowserOpener = Arc<dyn Fn(&str) -> std::result::Result<(), String> + Send + Sync>;

struct ActiveLogin {
    id: u64,
    token: CancellationToken,
}

/// Manages MCP server OAuth tokens, discovery hints, login cancellation, and refresh flights.
pub struct McpOAuthManager {
    auth_store_path: Mutex<Option<PathBuf>>,
    single_flight: SingleFlight<StoredOAuthToken>,
    pub(super) refresh_state: RefreshState,
    active_logins: Mutex<HashMap<String, ActiveLogin>>,
    next_login_id: Mutex<u64>,
    challenges: Mutex<HashMap<String, WwwAuthenticateChallenge>>,
    opener: Mutex<BrowserOpener>,
    login_timeout: Mutex<Duration>,
    http_timeout: Mutex<Duration>,
}

impl Default for McpOAuthManager {
    fn default() -> Self {
        Self::new()
    }
}

impl McpOAuthManager {
    pub fn new() -> Self {
        let opener: BrowserOpener =
            Arc::new(|url| pled_harness_auth::open_url(url).map_err(|e| e.to_string()));
        Self {
            auth_store_path: Mutex::new(None),
            single_flight: SingleFlight::new(),
            refresh_state: RefreshState::new(),
            active_logins: Mutex::new(HashMap::new()),
            next_login_id: Mutex::new(1),
            challenges: Mutex::new(HashMap::new()),
            opener: Mutex::new(opener),
            login_timeout: Mutex::new(DEFAULT_LOGIN_TIMEOUT),
            http_timeout: Mutex::new(DEFAULT_HTTP_TIMEOUT),
        }
    }

    /// Override the `AuthStore` file path (defaults to `Paths::discover().auth_file()`).
    pub fn set_auth_store_path(&self, path: Option<PathBuf>) {
        let mut guard = self
            .auth_store_path
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        *guard = path;
    }

    /// Override the browser launcher (used by tests to avoid spawning a system browser).
    pub fn set_browser_opener(&self, opener: BrowserOpener) {
        let mut guard = self.opener.lock().unwrap_or_else(|p| p.into_inner());
        *guard = opener;
    }

    /// Override the callback wait timeout (used by tests).
    pub fn set_login_timeout(&self, timeout: Duration) {
        let mut guard = self.login_timeout.lock().unwrap_or_else(|p| p.into_inner());
        *guard = timeout;
    }

    /// Override the discovery/registration/token HTTP timeout (used by tests).
    pub fn set_http_timeout(&self, timeout: Duration) {
        let mut guard = self.http_timeout.lock().unwrap_or_else(|p| p.into_inner());
        *guard = timeout;
    }

    pub(super) fn load_store(&self) -> Result<AuthStore, McpError> {
        let override_path = self
            .auth_store_path
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let res = match override_path {
            Some(path) => AuthStore::load_from(path),
            None => AuthStore::load(),
        };
        res.map_err(|e| McpError::Protocol(format!("failed to load auth store: {e}")))
    }

    pub(super) fn http_timeout(&self) -> Duration {
        *self.http_timeout.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub(super) fn login_timeout(&self) -> Duration {
        *self.login_timeout.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub(super) fn open_browser(&self, url: &str) -> bool {
        let opener = self
            .opener
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        match opener(url) {
            Ok(()) => true,
            Err(err) => {
                log::warn!("failed to open browser for MCP OAuth: {err}");
                false
            }
        }
    }

    pub(super) fn http_client(&self) -> Result<reqwest::Client, McpError> {
        pled_harness_net::client_builder(&pled_harness_net::ProxySetting::Inherit)
            .map_err(|e| McpError::Protocol(e.to_string()))?
            .timeout(self.http_timeout())
            .build()
            .map_err(McpError::Http)
    }

    /// Return whether an OAuth access token is currently stored for `server`.
    pub fn has_token(&self, server: &str) -> bool {
        let Ok(store) = self.load_store() else {
            return false;
        };
        let key = mcp_provider_key(server);
        store
            .get(&key)
            .is_some_and(|acc| acc.kind == "oauth" && !acc.access.trim().is_empty())
    }

    /// Parse and cache a `WWW-Authenticate` header for `server`.
    pub fn record_challenge(&self, server: &str, header: &str) -> WwwAuthenticateChallenge {
        let parsed = parse_www_authenticate(header);
        if parsed.resource_metadata.is_some() || parsed.scope.is_some() || parsed.error.is_some() {
            let mut guard = self.challenges.lock().unwrap_or_else(|p| p.into_inner());
            guard.insert(server.to_string(), parsed.clone());
        }
        parsed
    }

    /// Clear cached `WWW-Authenticate` challenge hints for `server`.
    pub fn clear_challenge(&self, server: &str) {
        let mut guard = self.challenges.lock().unwrap_or_else(|p| p.into_inner());
        guard.remove(server);
    }

    pub(super) fn cached_challenge(&self, server: &str) -> Option<WwwAuthenticateChallenge> {
        let guard = self.challenges.lock().unwrap_or_else(|p| p.into_inner());
        guard.get(server).cloned()
    }

    /// Return an `Authorization: Bearer` token for `server` when one is stored.
    ///
    /// Proactively refreshes tokens within [`super::REFRESH_WINDOW_SECS`] of expiry
    /// when a refresh token is stored. Returns `Ok(None)` when no token exists.
    pub async fn bearer_token(
        &self,
        server: &str,
        cfg: &McpServerConfig,
    ) -> Result<Option<String>, McpError> {
        let store = match self.load_store() {
            Ok(s) => s,
            Err(err) => {
                log::warn!("unable to read MCP OAuth store for '{server}': {err}");
                return Ok(None);
            }
        };
        let key = mcp_provider_key(server);
        let Some(account) = store.get(&key).filter(|a| a.kind == "oauth") else {
            return Ok(None);
        };
        let Some(token) = token_from_account(account) else {
            return Ok(Some(account.access.clone()));
        };
        if token_needs_refresh(token.expires_at, unix_now_secs())
            && token
                .refresh
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
        {
            return self
                .refresh_after_unauthorized(server, cfg, None, Some(&token.access))
                .await
                .map(Some);
        }
        Ok(Some(token.access))
    }

    /// Handle an HTTP `401 Unauthorized` response by coordinating at most one refresh.
    pub async fn refresh_after_unauthorized(
        &self,
        server: &str,
        _cfg: &McpServerConfig,
        www_authenticate: Option<&str>,
        rejected_token: Option<&str>,
    ) -> Result<String, McpError> {
        let challenge = www_authenticate.map(|hdr| self.record_challenge(server, hdr));
        let resource_metadata = challenge
            .as_ref()
            .and_then(|c| c.resource_metadata.clone())
            .or_else(|| {
                self.cached_challenge(server)
                    .and_then(|c| c.resource_metadata)
            });

        let key = mcp_provider_key(server);
        let current = self.read_stored_token(server, &key, resource_metadata.clone())?;
        if let Some(rejected) = rejected_token
            && current.access != rejected
        {
            // Another task already rotated the stored token while this request was in flight.
            return Ok(current.access);
        }
        if current
            .refresh
            .as_deref()
            .is_none_or(|rt| rt.trim().is_empty())
        {
            return Err(self.auth_required(
                server,
                "access token rejected and no refresh token is stored",
                resource_metadata,
            ));
        }

        if let Err(err) = self.refresh_state.ensure_allowed(&key) {
            return Err(self.auth_required(server, err.to_string(), resource_metadata));
        }

        let http_timeout = self.http_timeout();
        let flight_res = self
            .single_flight
            .run(&key, || async {
                let latest = self
                    .read_stored_token(server, &key, resource_metadata.clone())
                    .map_err(|e| AuthError::Refresh(e.to_string()))?;
                if let Some(rejected) = rejected_token
                    && latest.access != rejected
                {
                    return Ok(latest);
                }
                let refresh_tok = latest
                    .refresh
                    .as_deref()
                    .filter(|rt| !rt.trim().is_empty())
                    .ok_or_else(|| AuthError::Refresh("missing refresh token".to_string()))?;
                let client = self
                    .http_client()
                    .map_err(|e| AuthError::Refresh(e.to_string()))?;
                match refresh_access_token(&client, &latest.meta, refresh_tok, http_timeout).await {
                    Ok(updated) => {
                        self.persist_token(&key, &updated)
                            .map_err(|e| AuthError::Refresh(e.to_string()))?;
                        self.refresh_state.record_outcome(&key, Ok(()));
                        Ok(updated)
                    }
                    Err(err) => {
                        if err.terminal {
                            self.refresh_state.record_outcome(&key, Err(&err.message));
                        }
                        Err(AuthError::Refresh(err.message))
                    }
                }
            })
            .await;

        match flight_res {
            Ok(updated) => Ok(updated.access),
            Err(err) => {
                if self.refresh_state.ensure_allowed(&key).is_err() || !self.has_token(server) {
                    Err(self.auth_required(server, err.to_string(), resource_metadata))
                } else {
                    Err(McpError::Protocol(format!(
                        "OAuth token refresh failed for '{server}': {err}"
                    )))
                }
            }
        }
    }

    fn read_stored_token(
        &self,
        server: &str,
        key: &str,
        resource_metadata: Option<String>,
    ) -> Result<StoredOAuthToken, McpError> {
        let store = self.load_store()?;
        let Some(account) = store.get(key).filter(|a| a.kind == "oauth") else {
            return Err(self.auth_required(
                server,
                "sign in required to access this MCP server",
                resource_metadata,
            ));
        };
        token_from_account(account).ok_or_else(|| {
            self.auth_required(
                server,
                "stored OAuth token is missing refresh metadata; sign in again",
                resource_metadata,
            )
        })
    }

    pub(super) fn persist_token(
        &self,
        key: &str,
        token: &StoredOAuthToken,
    ) -> Result<(), McpError> {
        let mut store = self.load_store()?;
        let account =
            account_from_token(DEFAULT_ACCOUNT_LABEL, token).map_err(McpError::Protocol)?;
        store.upsert(key, account);
        store
            .save()
            .map_err(|e| McpError::Protocol(format!("failed to save auth store: {e}")))
    }

    pub(super) fn auth_required(
        &self,
        server: &str,
        message: impl Into<String>,
        resource_metadata: Option<String>,
    ) -> McpError {
        McpError::AuthRequired {
            server: server.to_string(),
            message: message.into(),
            resource_metadata,
        }
    }

    pub(super) fn register_login(&self, server: &str) -> (u64, CancellationToken) {
        let token = CancellationToken::new();
        let mut id_guard = self.next_login_id.lock().unwrap_or_else(|p| p.into_inner());
        let id = *id_guard;
        *id_guard += 1;
        drop(id_guard);

        let previous = {
            let mut active = self.active_logins.lock().unwrap_or_else(|p| p.into_inner());
            active.insert(
                server.to_string(),
                ActiveLogin {
                    id,
                    token: token.clone(),
                },
            )
        };
        if let Some(prev) = previous {
            prev.token.cancel();
        }
        (id, token)
    }

    pub(super) fn clear_login(&self, server: &str, id: u64) {
        let mut active = self.active_logins.lock().unwrap_or_else(|p| p.into_inner());
        if active.get(server).is_some_and(|entry| entry.id == id) {
            active.remove(server);
        }
    }

    /// Cancel an in-progress OAuth login for `server`, returning true if one was active.
    pub fn cancel_oauth(&self, server: &str) -> bool {
        let removed = {
            let mut active = self.active_logins.lock().unwrap_or_else(|p| p.into_inner());
            active.remove(server)
        };
        if let Some(entry) = removed {
            entry.token.cancel();
            true
        } else {
            false
        }
    }

    /// Remove stored OAuth credentials and cancel any in-flight login for `server`.
    pub fn logout_oauth(&self, server: &str) -> Result<(), McpError> {
        let _ = self.cancel_oauth(server);
        let key = mcp_provider_key(server);
        let mut store = self.load_store()?;
        if store.remove_provider(&key) {
            store
                .save()
                .map_err(|e| McpError::Protocol(format!("failed to save auth store: {e}")))?;
        }
        self.refresh_state.clear(&key);
        self.clear_challenge(server);
        Ok(())
    }
}
