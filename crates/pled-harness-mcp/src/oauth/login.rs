//! Interactive Authorization Code + PKCE (S256) login flow for HTTP MCP servers.

use std::sync::Arc;

use pled_harness_auth::store::mcp_provider_key;
use pled_harness_auth::{Pkce, PortPolicy, Progress, bind_callback_with, random_state};
use pled_harness_types::McpServerConfig;

use super::DEFAULT_CALLBACK_PATH;
use super::discovery::{register_dynamic_client, resolve_oauth_config};
use super::manager::McpOAuthManager;
use super::tokens::{StoredOAuthMeta, exchange_authorization_code};
use super::url::{urlencode, validate_oauth_url};
use crate::McpError;

impl McpOAuthManager {
    /// Run interactive Authorization Code + PKCE (S256) login for `server`.
    pub async fn start_oauth(
        &self,
        server: &str,
        server_cfg: &McpServerConfig,
        on_progress: Arc<dyn Fn(Progress) + Send + Sync>,
    ) -> Result<(), McpError> {
        let raw_url = server_cfg
            .url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                McpError::Protocol(format!("MCP server '{server}' has no HTTP URL for OAuth"))
            })?;
        let server_url = validate_oauth_url(raw_url).map_err(McpError::Protocol)?;

        let (login_id, cancel) = self.register_login(server);
        struct LoginGuard<'a> {
            mgr: &'a McpOAuthManager,
            server: &'a str,
            id: u64,
        }
        impl Drop for LoginGuard<'_> {
            fn drop(&mut self) {
                self.mgr.clear_login(self.server, self.id);
            }
        }
        let _guard = LoginGuard {
            mgr: self,
            server,
            id: login_id,
        };

        let policy = match server_cfg.oauth.as_ref().and_then(|c| c.callback_port) {
            Some(port) if port > 0 => PortPolicy::Exact(port),
            _ => PortPolicy::Ephemeral,
        };
        let listener = bind_callback_with(policy)
            .map_err(|e| McpError::Protocol(format!("OAuth callback bind failed: {e}")))?;
        let redirect_uri = listener.redirect_uri(DEFAULT_CALLBACK_PATH);

        let challenge = self.cached_challenge(server);
        let http_timeout = self.http_timeout();
        let client = self.http_client()?;

        let mut endpoints = tokio::select! {
            _ = cancel.cancelled() => return Err(McpError::Protocol("OAuth login cancelled".to_string())),
            res = resolve_oauth_config(
                &client,
                &server_url,
                server_cfg.oauth.as_ref(),
                challenge.as_ref().and_then(|c| c.resource_metadata.as_deref()),
                challenge.as_ref().and_then(|c| c.scope.as_deref()),
                http_timeout,
            ) => res.map_err(|e| self.auth_required(server, e, challenge.as_ref().and_then(|c| c.resource_metadata.clone())))?,
        };

        if endpoints.client_id.is_none() {
            let reg_url = endpoints.registration_url.as_deref().ok_or_else(|| {
                self.auth_required(
                    server,
                    "no client_id configured and server does not advertise registration_endpoint",
                    endpoints.resource_metadata.clone(),
                )
            })?;
            let reg = tokio::select! {
                _ = cancel.cancelled() => return Err(McpError::Protocol("OAuth login cancelled".to_string())),
                res = register_dynamic_client(&client, reg_url, &redirect_uri, &endpoints.scopes, http_timeout) => {
                    res.map_err(|e| McpError::Protocol(format!("OAuth registration failed: {e}")))?
                }
            };
            endpoints.client_id = Some(reg.client_id);
            endpoints.client_secret = reg.client_secret;
            endpoints.token_endpoint_auth_method = reg.token_endpoint_auth_method;
        }

        let client_id = endpoints.client_id.ok_or_else(|| {
            McpError::Protocol("OAuth client_id missing after registration".to_string())
        })?;
        let pkce = Pkce::generate();
        let state = random_state();
        let auth_url = build_authorization_url(
            &endpoints.authorization_url,
            &client_id,
            &redirect_uri,
            &pkce.challenge,
            &state,
            &endpoints.scopes,
            endpoints.resource.as_deref(),
        );

        let opened = self.open_browser(&auth_url);
        on_progress(Progress::OpenUrl {
            url: auth_url,
            opened,
        });
        on_progress(Progress::Waiting);

        let params = tokio::select! {
            _ = cancel.cancelled() => return Err(McpError::Protocol("OAuth login cancelled".to_string())),
            res = listener.wait(self.login_timeout(), &state) => {
                res.map_err(|e| McpError::Protocol(format!("OAuth callback failed: {e}")))?
            }
        };
        let code = params.into_result().map_err(|e| {
            self.auth_required(server, e.to_string(), endpoints.resource_metadata.clone())
        })?;

        on_progress(Progress::Exchanging);
        let meta = StoredOAuthMeta {
            token_url: endpoints.token_url,
            client_id,
            client_secret: endpoints.client_secret,
            token_endpoint_auth_method: endpoints.token_endpoint_auth_method,
            resource: endpoints.resource,
            resource_metadata: endpoints.resource_metadata,
            issuer: endpoints.issuer,
            scopes: endpoints.scopes,
        };
        let token = tokio::select! {
            _ = cancel.cancelled() => return Err(McpError::Protocol("OAuth login cancelled".to_string())),
            res = exchange_authorization_code(&client, &meta, &code, &pkce.verifier, &redirect_uri, http_timeout) => {
                res.map_err(|e| self.auth_required(server, e.message, meta.resource_metadata.clone()))?
            }
        };

        let key = mcp_provider_key(server);
        self.persist_token(&key, &token)?;
        self.refresh_state.clear(&key);
        self.clear_challenge(server);
        Ok(())
    }
}

fn build_authorization_url(
    authorization_endpoint: &str,
    client_id: &str,
    redirect_uri: &str,
    challenge: &str,
    state: &str,
    scopes: &[String],
    resource: Option<&str>,
) -> String {
    let sep = if authorization_endpoint.contains('?') {
        "&"
    } else {
        "?"
    };
    let mut url = format!(
        "{authorization_endpoint}{sep}response_type=code&client_id={}&redirect_uri={}&code_challenge={}&code_challenge_method=S256&state={}",
        urlencode(client_id),
        urlencode(redirect_uri),
        urlencode(challenge),
        urlencode(state),
    );
    if !scopes.is_empty() {
        url.push_str(&format!("&scope={}", urlencode(&scopes.join(" "))));
    }
    if let Some(res) = resource.filter(|s| !s.is_empty()) {
        url.push_str(&format!("&resource={}", urlencode(res)));
    }
    url
}
