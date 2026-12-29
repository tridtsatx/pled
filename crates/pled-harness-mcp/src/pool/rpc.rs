//! Tool, resource and prompt requests with one retry for a dead client.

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
        if let Err(ref err @ McpError::AuthRequired { .. }) = res {
            self.record_auth_required(server, err);
            return res;
        }
        let should_retry = match &res {
            Ok(_) => false,
            Err(McpError::Closed) => true,
            Err(McpError::AuthRequired { .. }) => false,
            Err(
                McpError::UnknownServer(_)
                | McpError::ServerDisabled(_)
                | McpError::Spawn { .. }
                | McpError::Protocol(_)
                | McpError::Timeout(_)
                | McpError::Server { .. }
                | McpError::Http(_)
                | McpError::Io(_)
                | McpError::Json(_),
            ) => !client.is_alive(),
        };

        if should_retry {
            {
                let mut clients = self.clients.lock().await;
                clients.remove(server);
            }
            let (fresh, guard) = self.acquire_client(server).await?;
            let res = f(fresh).await;
            drop(guard);
            if let Err(ref err @ McpError::AuthRequired { .. }) = res {
                self.record_auth_required(server, err);
            }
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
        let tool = tool.to_string();
        self.with_retry(server, |c| {
            let tool = tool.clone();
            let args = args.clone();
            async move { c.call_tool(&tool, args, timeout).await }
        })
        .await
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
