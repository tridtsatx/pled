//! Typed daemon commands over the client's request/reply API.

use std::collections::BTreeMap;

use pled_harness_types::model::ModelInfo;
use pled_harness_types::state::SessionMeta;
use pled_harness_types::{
    McpServerInfo, PluginCommandOutcome, PluginInfo, Reply, Request, SessionId,
};

use super::Client;
use crate::ClientError;

impl Client {
    /// `request` expecting `Reply::Ok`; `Reply::Error` becomes `ClientError::Daemon`.
    pub async fn ok(&self, req: Request) -> Result<(), ClientError> {
        match self.request(req).await? {
            Reply::Ok => Ok(()),
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            Reply::FusionRejected { reason } => Err(ClientError::FusionRejected(reason)),
            other => Err(ClientError::UnexpectedReply {
                request: "ok".into(),
                reply: format!("{other:?}"),
            }),
        }
    }

    /// List MCP servers and their status.
    pub async fn list_mcp_servers(&self) -> Result<Vec<McpServerInfo>, ClientError> {
        match self.request(Request::ListMcpServers).await? {
            Reply::McpServers { servers } => Ok(servers),
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            other => Err(ClientError::UnexpectedReply {
                request: "list_mcp_servers".into(),
                reply: format!("{other:?}"),
            }),
        }
    }

    /// Restart one MCP server.
    pub async fn restart_mcp_server(&self, server: impl Into<String>) -> Result<(), ClientError> {
        self.ok(Request::RestartMcpServer {
            server: server.into(),
        })
        .await
    }

    /// Enable or disable one MCP server.
    pub async fn set_mcp_server_enabled(
        &self,
        server: impl Into<String>,
        enabled: bool,
    ) -> Result<(), ClientError> {
        self.ok(Request::SetMcpServerEnabled {
            server: server.into(),
            enabled,
        })
        .await
    }

    /// Render an MCP prompt.
    pub async fn get_mcp_prompt(
        &self,
        server: impl Into<String>,
        name: impl Into<String>,
        args: BTreeMap<String, String>,
    ) -> Result<String, ClientError> {
        match self
            .request(Request::GetMcpPrompt {
                server: server.into(),
                name: name.into(),
                args,
            })
            .await?
        {
            Reply::McpPrompt { text } => Ok(text),
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            other => Err(ClientError::UnexpectedReply {
                request: "get_mcp_prompt".into(),
                reply: format!("{other:?}"),
            }),
        }
    }

    /// List loaded plugins.
    pub async fn list_plugins(&self) -> Result<Vec<PluginInfo>, ClientError> {
        match self.request(Request::ListPlugins).await? {
            Reply::Plugins { plugins } => Ok(plugins),
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            other => Err(ClientError::UnexpectedReply {
                request: "list_plugins".into(),
                reply: format!("{other:?}"),
            }),
        }
    }

    /// Run a plugin slash command.
    pub async fn run_plugin_command(
        &self,
        name: impl Into<String>,
        args: impl Into<String>,
    ) -> Result<PluginCommandOutcome, ClientError> {
        match self
            .request(Request::RunPluginCommand {
                name: name.into(),
                args: args.into(),
            })
            .await?
        {
            Reply::PluginCommand(outcome) => Ok(outcome),
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            other => Err(ClientError::UnexpectedReply {
                request: "run_plugin_command".into(),
                reply: format!("{other:?}"),
            }),
        }
    }

    /// The first page of recent sessions, all of them or those created in
    /// `cwd`.
    pub async fn list_sessions(
        &self,
        limit: u32,
        cwd: Option<std::path::PathBuf>,
    ) -> Result<Vec<SessionMeta>, ClientError> {
        let request = Request::ListSessions {
            limit,
            cwd,
            before: None,
        };
        match self.request(request).await? {
            Reply::Sessions { sessions, .. } => Ok(sessions),
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            other => Err(ClientError::UnexpectedReply {
                request: "list_sessions".into(),
                reply: format!("{other:?}"),
            }),
        }
    }

    /// Clone or branch a stored session into a new session.
    pub async fn clone_session(
        &self,
        session: SessionId,
        upto_item_seq: Option<u64>,
        exclusive: bool,
        name: Option<String>,
    ) -> Result<SessionMeta, ClientError> {
        match self
            .request(Request::CloneSession {
                session,
                upto_item_seq,
                exclusive,
                name,
            })
            .await?
        {
            Reply::SessionCloned { meta } => Ok(meta),
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            other => Err(ClientError::UnexpectedReply {
                request: "clone_session".into(),
                reply: format!("{other:?}"),
            }),
        }
    }

    /// List available models.
    pub async fn list_models(&self) -> Result<Vec<ModelInfo>, ClientError> {
        match self.request(Request::ListModels).await? {
            Reply::Models { models } => Ok(models),
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            other => Err(ClientError::UnexpectedReply {
                request: "list_models".into(),
                reply: format!("{other:?}"),
            }),
        }
    }
}
