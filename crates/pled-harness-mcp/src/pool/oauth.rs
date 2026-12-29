//! OAuth lifecycle helpers exposed on [`McpPool`].

use std::path::PathBuf;
use std::sync::Arc;

use super::McpPool;
use crate::oauth::{McpOAuthManager, OAuthProgress};
use crate::{McpError, ServerStatus};

impl McpPool {
    /// Access the pool's shared OAuth manager (for test hooks or status queries).
    pub fn oauth(&self) -> &Arc<McpOAuthManager> {
        &self.oauth
    }

    /// Override the `AuthStore` path used for MCP OAuth tokens (defaults to `Paths::discover().auth_file()`).
    pub fn set_auth_store_path(&self, path: Option<PathBuf>) {
        self.oauth.set_auth_store_path(path);
    }

    /// Return true when OAuth tokens are stored for `server` under `mcp:<server>`.
    pub fn is_oauth_signed_in(&self, server: &str) -> bool {
        self.oauth.has_token(server)
    }

    /// Return true when `server`'s current status is [`ServerStatus::AuthRequired`].
    pub fn is_auth_required(&self, server: &str) -> bool {
        let statuses = self.statuses.read().unwrap_or_else(|p| p.into_inner());
        matches!(
            statuses.get(server),
            Some(ServerStatus::AuthRequired { .. })
        )
    }

    /// Start interactive OAuth login (RFC 9728 / 8414 / 7591 + PKCE) for `server`.
    ///
    /// Reports progress through `on_progress` and persists tokens in `AuthStore`
    /// under `mcp:<server>`. On success, drops any stale client and resets status
    /// from `AuthRequired` to `Stopped` so the next call connects with the fresh token.
    pub async fn start_oauth(
        &self,
        server: &str,
        on_progress: Arc<dyn Fn(OAuthProgress) + Send + Sync>,
    ) -> Result<(), McpError> {
        let cfg = self.server_config(server)?;
        self.oauth.start_oauth(server, &cfg, on_progress).await?;

        let old_client = {
            let mut clients = self.clients.lock().await;
            clients.remove(server).map(|p| Arc::clone(&p.client))
        };
        if let Some(client) = old_client {
            client.shutdown().await;
        }
        let mut statuses = self.statuses.write().unwrap_or_else(|p| p.into_inner());
        statuses.insert(server.to_string(), ServerStatus::Stopped);
        Ok(())
    }

    /// Cancel an in-progress OAuth login for `server`. Returns true if one was active.
    pub fn cancel_oauth(&self, server: &str) -> bool {
        self.oauth.cancel_oauth(server)
    }

    /// Remove stored OAuth tokens for `server`, cancel any in-flight login, shut down
    /// any live client, and reset status to `Stopped`.
    pub async fn logout_oauth(&self, server: &str) -> Result<(), McpError> {
        self.oauth.logout_oauth(server)?;
        let old_client = {
            let mut clients = self.clients.lock().await;
            clients.remove(server).map(|p| Arc::clone(&p.client))
        };
        if let Some(client) = old_client {
            client.shutdown().await;
        }
        let mut statuses = self.statuses.write().unwrap_or_else(|p| p.into_inner());
        statuses.insert(server.to_string(), ServerStatus::Stopped);
        Ok(())
    }

    pub(super) fn record_start_error(&self, server: &str, err: &McpError) {
        let next = match err {
            McpError::AuthRequired {
                message,
                resource_metadata,
                ..
            } => ServerStatus::AuthRequired {
                message: message.clone(),
                resource_metadata: resource_metadata.clone(),
            },
            other => ServerStatus::Failed(other.to_string()),
        };
        let mut statuses = self.statuses.write().unwrap_or_else(|p| p.into_inner());
        statuses.insert(server.to_string(), next);
    }

    pub(super) fn record_auth_required(&self, server: &str, err: &McpError) {
        if let McpError::AuthRequired {
            message,
            resource_metadata,
            ..
        } = err
        {
            let mut statuses = self.statuses.write().unwrap_or_else(|p| p.into_inner());
            statuses.insert(
                server.to_string(),
                ServerStatus::AuthRequired {
                    message: message.clone(),
                    resource_metadata: resource_metadata.clone(),
                },
            );
        }
    }
}
