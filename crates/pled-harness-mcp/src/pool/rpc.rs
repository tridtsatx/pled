//! Tool requests without replay, and resource/prompt reads with one dead-client retry.

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use super::McpPool;
use crate::{McpCallResult, McpClient, McpError};

impl McpPool {
    async fn with_retry<T, F, Fut>(&self, server: &str, f: F) -> Result<T, McpError>
    where
        F: Fn(Arc<McpClient>) -> Fut,
        Fut: Future<Output = Result<T, McpError>>,
    {
        let (client, guard) = self.acquire_client(server).await?;
        let res = f(Arc::clone(&client)).await;
        drop(guard);
        let is_dead = matches!(res, Err(McpError::Closed)) || !client.is_alive();

        if is_dead && res.is_err() {
            {
                let mut clients = self.clients.lock().await;
                if clients
                    .get(server)
                    .is_some_and(|pooled| Arc::ptr_eq(&pooled.client, &client))
                {
                    clients.remove(server);
                }
            }
            let (fresh, guard) = self.acquire_client(server).await?;
            let res = f(fresh).await;
            drop(guard);
            res
        } else {
            res
        }
    }

    pub async fn call(
        &self,
        server: &str,
        tool: &str,
        args: Value,
    ) -> Result<McpCallResult, McpError> {
        let cfg = self.server_config(server)?;
        let timeout = Duration::from_secs(if cfg.timeout_secs == 0 {
            60
        } else {
            cfg.timeout_secs
        });
        // EOF can mean the server executed the call but never sent the reply.
        let (client, _guard) = self.acquire_client(server).await?;
        client.call_tool(tool, args, timeout).await
    }

    pub async fn read_resource(&self, server: &str, uri: &str) -> Result<String, McpError> {
        let uri = uri.to_string();
        self.with_retry(server, |c| {
            let uri = uri.clone();
            async move { c.read_resource(&uri).await }
        })
        .await
    }

    pub async fn get_prompt(
        &self,
        server: &str,
        name: &str,
        args: Value,
    ) -> Result<String, McpError> {
        let name = name.to_string();
        self.with_retry(server, |c| {
            let name = name.clone();
            let args = args.clone();
            async move { c.get_prompt(&name, args).await }
        })
        .await
    }
}
