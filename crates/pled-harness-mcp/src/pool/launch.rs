//! Launch MCP clients and retire stdio clients when the sandbox policy changes.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use pled_harness_sandbox::SandboxLaunch;
use pled_harness_types::McpServerConfig;

use super::McpPool;
use crate::{McpClient, McpError};

impl McpPool {
    /// Replace the stdio policy under the same lock that publishes handshakes.
    /// Do not hold it over I/O or interrupt unrelated HTTP requests.
    pub async fn set_sandbox(&self, launch: Option<Arc<SandboxLaunch>>) {
        let retired = {
            let mut clients = self.clients.lock().await;
            if !self.sandbox.send_if_modified(|current| {
                let changed = match (&*current, &launch) {
                    (Some(old), Some(new)) => old.policy != new.policy || old.bridge != new.bridge,
                    (None, None) => false,
                    _ => true,
                };
                if changed {
                    *current = launch;
                }
                changed
            }) {
                return;
            }
            clients
                .extract_if(|_, pooled| pooled.client.is_stdio())
                .map(|(_, pooled)| pooled)
                .collect::<Vec<_>>()
        };
        for pooled in retired {
            pooled.client.shutdown().await;
        }
    }

    pub fn sandbox(&self) -> Option<Arc<SandboxLaunch>> {
        self.sandbox.borrow().clone()
    }

    pub(super) async fn start_client_internal(
        &self,
        server: &str,
        cfg: &McpServerConfig,
        sandbox: Option<Arc<SandboxLaunch>>,
    ) -> Result<Arc<McpClient>, McpError> {
        log::info!("starting MCP server '{server}'");
        let sampling_handler = self
            .sampling_handler
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let sampling_enabled = self.sampling_enabled.load(Ordering::Relaxed);
        let sampling_max_tokens = self.sampling_max_tokens.load(Ordering::Relaxed);
        // A confined server belongs to the sandbox's directory, not to wherever the
        // daemon happened to start (which the sandbox may not even show).
        let cwd = self.cwd.clone().or_else(|| {
            sandbox
                .as_ref()
                .filter(|launch| launch.policy.is_enforced())
                .map(|launch| launch.policy.project_root.clone())
        });

        let client = McpClient::start_with_sampling(
            server,
            cfg,
            cwd.as_deref(),
            sampling_handler,
            sampling_enabled,
            sampling_max_tokens,
            sandbox,
        )
        .await
        .map_err(|e| {
            log::warn!("failed to start MCP server '{server}': {e}");
            match e {
                McpError::Spawn { server, source } => McpError::Spawn { server, source },
                other => McpError::Spawn {
                    server: server.to_string(),
                    source: std::io::Error::other(other.to_string()),
                },
            }
        })?;

        log::info!("MCP server '{server}' started successfully");
        Ok(Arc::new(client))
    }
}
