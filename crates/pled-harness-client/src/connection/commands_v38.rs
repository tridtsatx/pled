//! Typed helpers for protocol v38 daemon requests.

use std::path::PathBuf;
use std::time::Duration;

use pled_harness_types::{
    MediaGenResult, MediaKind, MemoryEntryWire, MemoryKindWire, MemoryScopeWire,
    PermissionRuleKindWire, PermissionRuleScopeWire, PermissionRuleWire, PluginInfo, PromptVariant,
    Reply, Request, UsageOverview, UsagePeriod,
};

use super::Client;
use crate::ClientError;

/// Client IPC deadline for image generation (above provider submit/poll/download budget).
pub const IMAGE_GENERATION_TIMEOUT: Duration = Duration::from_secs(300);
/// Client IPC deadline for video generation (above provider 360s poll + 180s download budget).
pub const VIDEO_GENERATION_TIMEOUT: Duration = Duration::from_secs(600);

/// Parameters for [`Client::generate_media`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenerateMediaParams {
    pub kind: MediaKind,
    pub prompt: String,
    pub model: Option<String>,
    pub size: Option<String>,
    pub aspect_ratio: Option<String>,
    pub duration_secs: Option<u32>,
    pub count: Option<u8>,
    pub reference_images: Vec<String>,
    pub output_path: Option<String>,
}

impl GenerateMediaParams {
    pub fn new(kind: MediaKind, prompt: impl Into<String>) -> Self {
        Self {
            kind,
            prompt: prompt.into(),
            model: None,
            size: None,
            aspect_ratio: None,
            duration_secs: None,
            count: None,
            reference_images: Vec::new(),
            output_path: None,
        }
    }
}

/// Parameters for [`Client::save_memory`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveMemoryParams {
    pub id: Option<String>,
    pub scope: MemoryScopeWire,
    pub kind: MemoryKindWire,
    pub title: String,
    pub text: String,
    pub tags: Vec<String>,
    pub pinned: bool,
    pub cwd: Option<PathBuf>,
}

impl Client {
    /// Fetch live provider quotas, credit balances, and aggregated SQLite spend.
    pub async fn get_usage_overview(
        &self,
        period: UsagePeriod,
        refresh_quotas: bool,
    ) -> Result<UsageOverview, ClientError> {
        match self
            .request(Request::GetUsageOverview {
                period,
                refresh_quotas,
            })
            .await?
        {
            Reply::UsageOverview(overview) => Ok(*overview),
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            other => Err(ClientError::UnexpectedReply {
                request: "get_usage_overview".into(),
                reply: format!("{other:?}"),
            }),
        }
    }

    /// Generate an image or video.
    pub async fn generate_media(
        &self,
        params: GenerateMediaParams,
    ) -> Result<MediaGenResult, ClientError> {
        let timeout = match params.kind {
            MediaKind::Image => IMAGE_GENERATION_TIMEOUT,
            MediaKind::Video => VIDEO_GENERATION_TIMEOUT,
        };
        match self
            .request_with_timeout(
                Request::GenerateMedia {
                    kind: params.kind,
                    prompt: params.prompt,
                    model: params.model,
                    size: params.size,
                    aspect_ratio: params.aspect_ratio,
                    duration_secs: params.duration_secs,
                    count: params.count,
                    reference_images: params.reference_images,
                    output_path: params.output_path,
                },
                timeout,
            )
            .await?
        {
            Reply::MediaGenerated(result) => Ok(*result),
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            other => Err(ClientError::UnexpectedReply {
                request: "generate_media".into(),
                reply: format!("{other:?}"),
            }),
        }
    }

    /// List or search `memory.db` notes (read-only; does not bump recall counts).
    pub async fn list_memories(
        &self,
        query: Option<String>,
        scope: Option<MemoryScopeWire>,
        kind: Option<MemoryKindWire>,
        limit: Option<u32>,
        cwd: Option<PathBuf>,
    ) -> Result<Vec<MemoryEntryWire>, ClientError> {
        match self
            .request(Request::ListMemories {
                query,
                scope,
                kind,
                limit,
                cwd,
            })
            .await?
        {
            Reply::Memories { entries } => Ok(entries),
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            other => Err(ClientError::UnexpectedReply {
                request: "list_memories".into(),
                reply: format!("{other:?}"),
            }),
        }
    }

    /// Create or update a `memory.db` note. Local connections only.
    pub async fn save_memory(
        &self,
        params: SaveMemoryParams,
    ) -> Result<MemoryEntryWire, ClientError> {
        match self
            .request(Request::SaveMemory {
                id: params.id,
                scope: params.scope,
                kind: params.kind,
                title: params.title,
                text: params.text,
                tags: params.tags,
                pinned: params.pinned,
                cwd: params.cwd,
            })
            .await?
        {
            Reply::MemorySaved(entry) => Ok(*entry),
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            other => Err(ClientError::UnexpectedReply {
                request: "save_memory".into(),
                reply: format!("{other:?}"),
            }),
        }
    }

    /// Delete a `memory.db` note. Local connections only.
    pub async fn delete_memory(
        &self,
        id: impl Into<String>,
        scope: MemoryScopeWire,
        cwd: Option<PathBuf>,
    ) -> Result<(), ClientError> {
        self.ok(Request::DeleteMemory {
            id: id.into(),
            scope,
            cwd,
        })
        .await
    }

    /// Pin or unpin a `memory.db` note. Local connections only.
    pub async fn set_memory_pinned(
        &self,
        id: impl Into<String>,
        scope: MemoryScopeWire,
        pinned: bool,
        cwd: Option<PathBuf>,
    ) -> Result<MemoryEntryWire, ClientError> {
        match self
            .request(Request::SetMemoryPinned {
                id: id.into(),
                scope,
                pinned,
                cwd,
            })
            .await?
        {
            Reply::MemorySaved(entry) => Ok(*entry),
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            other => Err(ClientError::UnexpectedReply {
                request: "set_memory_pinned".into(),
                reply: format!("{other:?}"),
            }),
        }
    }

    /// List global, project, and active-session permission rules.
    pub async fn list_permission_rules(
        &self,
        cwd: Option<PathBuf>,
    ) -> Result<Vec<PermissionRuleWire>, ClientError> {
        match self.request(Request::ListPermissionRules { cwd }).await? {
            Reply::PermissionRules { rules } => Ok(rules),
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            other => Err(ClientError::UnexpectedReply {
                request: "list_permission_rules".into(),
                reply: format!("{other:?}"),
            }),
        }
    }

    /// Add or remove a global, project, or session permission rule. Local connections only.
    pub async fn mutate_permission_rule(
        &self,
        scope: PermissionRuleScopeWire,
        kind: PermissionRuleKindWire,
        rule: impl Into<String>,
        remove: bool,
        cwd: Option<PathBuf>,
    ) -> Result<Vec<PermissionRuleWire>, ClientError> {
        match self
            .request(Request::MutatePermissionRule {
                scope,
                kind,
                rule: rule.into(),
                remove,
                cwd,
            })
            .await?
        {
            Reply::PermissionRules { rules } => Ok(rules),
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            other => Err(ClientError::UnexpectedReply {
                request: "mutate_permission_rule".into(),
                reply: format!("{other:?}"),
            }),
        }
    }

    /// Clear all runtime `AllowSession` grants for the attached session.
    pub async fn clear_session_permission_grants(&self) -> Result<(), ClientError> {
        self.ok(Request::ClearSessionPermissionGrants).await
    }

    /// Override the attached session's prompt profile (`None` clears the override).
    pub async fn set_profile(&self, profile: Option<PromptVariant>) -> Result<(), ClientError> {
        self.ok(Request::SetProfile { profile }).await
    }

    /// Start interactive OAuth login for an HTTP MCP server. Local connections only.
    pub async fn mcp_auth(&self, server: impl Into<String>) -> Result<(), ClientError> {
        self.ok(Request::McpAuth {
            server: server.into(),
        })
        .await
    }

    /// Cancel an in-progress MCP OAuth flow. Local connections only.
    pub async fn cancel_mcp_auth(&self, server: impl Into<String>) -> Result<(), ClientError> {
        self.ok(Request::CancelMcpAuth {
            server: server.into(),
        })
        .await
    }

    /// Clear stored OAuth tokens for an MCP server. Local connections only.
    pub async fn mcp_logout(&self, server: impl Into<String>) -> Result<(), ClientError> {
        self.ok(Request::McpLogout {
            server: server.into(),
        })
        .await
    }

    /// Hot-reload disk plugins into the running daemon. Local connections only.
    pub async fn reload_plugins(&self) -> Result<Vec<PluginInfo>, ClientError> {
        match self.request(Request::ReloadPlugins).await? {
            Reply::Plugins { plugins } => Ok(plugins),
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            other => Err(ClientError::UnexpectedReply {
                request: "reload_plugins".into(),
                reply: format!("{other:?}"),
            }),
        }
    }
}
