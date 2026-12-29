//! Request limits checked before the daemon acts on client input.

use std::collections::BTreeMap;

use super::{
    ARGS_MAX_BYTES, AgentCursor, Attach, MARKETPLACE_SOURCE_MAX_CHARS, MAX_BULK_SESSIONS,
    MAX_HISTORY_PAGE, MAX_SESSION_PAGE, MAX_SESSION_SEARCH_HITS, MAX_TASK_TAIL_LINES,
    MAX_TOOL_OUTPUT_PAGE_BYTES, MESSAGE_ID_MAX_CHARS, PLUGIN_NAME_MAX_CHARS, PROMPT_MAX_BYTES,
    PROMPT_MAX_IMAGES, PROVIDER_MAX_CHARS, QUERY_MAX_CHARS, REASON_MAX_CHARS, Request,
    SERVER_NAME_MAX_CHARS, SUBSCRIBE_MAX_AGENTS, VOICE_CHUNK_MAX_B64_BYTES,
    VOICE_LANGUAGE_MAX_CHARS, VOICE_PROMPT_MAX_CHARS,
};
use crate::context_breakdown::MAX_CONTEXT_ITEMS;
use crate::files::{FileAttachment, MAX_UPLOAD_BYTES, UPLOAD_CHUNK_BASE64_MAX};
use crate::message::ImageSource;
use crate::path_read::MAX_STAT_PATHS;
use crate::question::FREE_TEXT_MAX_CHARS;
use crate::remote::REMOTE_DEVICE_NAME_MAX_CHARS;
use crate::state::{
    ID_MAX_CHARS, LimitError, LimitUnit, NAME_MAX_CHARS, PATH_MAX_BYTES, TEXT_MAX_CHARS,
    TITLE_MAX_CHARS, check_bytes, check_chars, check_count, check_route, limit_error,
};

impl Attach {
    /// Whether the attach request fits the caps the wire contract sets.
    pub fn validate(&self) -> Result<(), LimitError> {
        match self {
            Self::New { cwd, model, .. } => {
                check_bytes("attach cwd", &cwd.to_string_lossy(), PATH_MAX_BYTES)?;
                if let Some(route) = model {
                    check_route(route)?;
                }
                Ok(())
            }
            Self::Resume { session } => check_id("resumed session", session.as_str()),
            Self::Latest { cwd } => {
                check_bytes("attach cwd", &cwd.to_string_lossy(), PATH_MAX_BYTES)
            }
        }
    }
}

impl AgentCursor {
    pub(super) fn validate(&self) -> Result<(), LimitError> {
        check_id("agent cursor", self.id.as_str())
    }
}

impl Request {
    /// Whether the request fits the caps the wire contract sets. A daemon calls
    /// this before it acts: every field here arrives from a client, and one
    /// unbounded field is enough to blow up a transcript, a pane or the store.
    pub fn validate(&self) -> Result<(), LimitError> {
        match self {
            Self::Hello(hello) => {
                check_id("hello client id", hello.client_id.as_str())?;
                check_chars("hello app version", &hello.app_version, NAME_MAX_CHARS)
            }
            Self::Attach(attach) => attach.validate(),
            Self::Detach
            | Self::CloseSession
            | Self::Interrupt
            | Self::InterruptAll
            | Self::GetSnapshot
            | Self::ListModels
            | Self::RefreshModels
            | Self::Compact
            | Self::ClearContext
            | Self::DetachTurn
            | Self::Ping
            | Self::ListMcpServers
            | Self::ListPlugins
            | Self::ListSkills
            | Self::ListCronJobs
            | Self::ListMonitors
            | Self::ListAuth
            | Self::DebugStats
            | Self::NetworkStatus
            | Self::NetworkRetest
            | Self::RemoteStatus
            | Self::RemoteStartPairing
            | Self::RemoteStartLocalPairing
            | Self::RemoteCancelPairing
            | Self::UpdateStatus
            | Self::UpdateCheck
            | Self::UpdateInstall
            | Self::TelemetryStatus
            | Self::TelemetrySetEnabled { .. }
            | Self::TelemetryNewId
            | Self::TelemetryDeleteData
            | Self::DiskUsage
            | Self::DiskClearCache
            | Self::DiskDeleteOldLogs
            | Self::ShutdownIfIdle
            | Self::Shutdown { .. } => Ok(()),
            Self::PreviewBugReport {
                session,
                title,
                description,
                ..
            }
            | Self::SubmitBugReport {
                session,
                title,
                description,
                ..
            } => {
                if let Some(sid) = session {
                    check_id("bug report session", sid.as_str())?;
                }
                check_chars(
                    "bug report title",
                    title,
                    crate::reports::REPORT_TITLE_MAX_CHARS,
                )?;
                check_chars(
                    "bug report description",
                    description,
                    crate::reports::REPORT_BODY_MAX_CHARS,
                )
            }
            Self::SubmitFeedback {
                session, message, ..
            } => {
                if let Some(sid) = session {
                    check_id("feedback session", sid.as_str())?;
                }
                check_chars(
                    "feedback message",
                    message,
                    crate::reports::REPORT_BODY_MAX_CHARS,
                )
            }
            Self::Subscribe { agents, .. } => {
                check_count("subscribed agents", agents.len(), SUBSCRIBE_MAX_AGENTS)?;
                for agent in agents {
                    check_id("subscribed agent", agent.as_str())?;
                }
                Ok(())
            }
            Self::UserMessage {
                text,
                images,
                message_id,
                attachments,
                files,
            } => {
                check_bytes("prompt text", text, PROMPT_MAX_BYTES)?;
                check_count("prompt images", images.len(), PROMPT_MAX_IMAGES)?;
                for image in images {
                    match image {
                        ImageSource::Bytes { mime, .. } | ImageSource::Stored { mime, .. } => {
                            check_chars("image mime", mime, NAME_MAX_CHARS)?;
                        }
                        ImageSource::Upload { hash, mime, name } => {
                            check_sha256("image upload hash", hash)?;
                            check_chars("image mime", mime, NAME_MAX_CHARS)?;
                            check_bytes("image upload name", name, PATH_MAX_BYTES)?;
                        }
                        ImageSource::Path(_) => {}
                    }
                }
                check_count(
                    "prompt attachments",
                    attachments.len(),
                    crate::MAX_IMAGES_PER_MESSAGE,
                )?;
                for attachment in attachments {
                    check_chars("attachment mime", &attachment.mime, NAME_MAX_CHARS)?;
                    check_bytes(
                        "attachment name",
                        attachment.name.as_deref().unwrap_or(""),
                        PATH_MAX_BYTES,
                    )?;
                }
                check_count("prompt files", files.len(), crate::MAX_FILES_PER_MESSAGE)?;
                for file in files {
                    match file {
                        FileAttachment::Path { path } => {
                            check_bytes("attached path", path, PATH_MAX_BYTES)?;
                        }
                        FileAttachment::Upload { hash, name } => {
                            check_sha256("attached upload hash", hash)?;
                            check_bytes("attached upload name", name, PATH_MAX_BYTES)?;
                        }
                    }
                }
                check_chars(
                    "prompt message id",
                    message_id.as_deref().unwrap_or(""),
                    MESSAGE_ID_MAX_CHARS,
                )
            }
            Self::UploadChunk {
                sha256,
                name,
                size,
                offset,
                upload,
                data,
            } => {
                check_sha256("upload hash", sha256)?;
                check_id("upload id", upload.as_deref().unwrap_or(""))?;
                check_bytes("upload name", name, PATH_MAX_BYTES)?;
                check_size("upload size", *size, MAX_UPLOAD_BYTES)?;
                check_size("upload offset", *offset, *size)?;
                check_bytes("upload data", data, UPLOAD_CHUNK_BASE64_MAX)
            }
            Self::PermissionReply {
                permission, reason, ..
            } => {
                check_id("permission reply", permission.as_str())?;
                check_chars(
                    "permission reason",
                    reason.as_deref().unwrap_or(""),
                    REASON_MAX_CHARS,
                )
            }
            Self::ExplainPermission { permission } => {
                check_id("explained permission", permission.as_str())
            }
            Self::SetModel(route) => check_route(route),
            Self::SetFusion { fusion } => match fusion {
                Some(choice) => {
                    if let Some(provider) = &choice.provider {
                        check_chars("fusion provider", provider, NAME_MAX_CHARS)?;
                    }
                    choice
                        .lead
                        .iter()
                        .chain(choice.sidekick.iter())
                        .try_for_each(check_route)
                }
                None => Ok(()),
            },
            Self::SetEffort { .. }
            | Self::SetAutoEffort { .. }
            | Self::SetMode { .. }
            | Self::SetZdr { .. } => Ok(()),
            Self::SetModelFlag { model, .. } => check_chars("model flag", model, TITLE_MAX_CHARS),
            Self::StopAgent { agent } => check_id("stopped agent", agent.as_str()),
            Self::SteerAgent { agent, text, .. } => {
                check_id("steered agent", agent.as_str())?;
                check_bytes("steer text", text, PROMPT_MAX_BYTES)?;
                if text.trim().is_empty() {
                    return Err(limit_error("steer text", 0, 1, LimitUnit::Chars));
                }
                Ok(())
            }
            Self::GetToolCall { agent, call_id } => {
                check_id("tool call agent", agent.as_str())?;
                check_id("tool call", call_id.as_str())
            }
            Self::ReadToolOutput {
                agent,
                call_id,
                max_bytes,
                ..
            } => {
                check_id("tool output agent", agent.as_str())?;
                check_id("tool output call", call_id.as_str())?;
                check_page("tool output page", *max_bytes, MAX_TOOL_OUTPUT_PAGE_BYTES)
            }
            Self::StatPaths { paths } => {
                check_count("stat paths", paths.len(), MAX_STAT_PATHS)?;
                paths
                    .iter()
                    .try_for_each(|path| check_bytes("stat path", path, PATH_MAX_BYTES))
            }
            Self::ReadPath {
                path, max_bytes, ..
            } => {
                check_bytes("read path", path, PATH_MAX_BYTES)?;
                check_page("read path page", *max_bytes, MAX_TOOL_OUTPUT_PAGE_BYTES)
            }
            Self::KillTask { task } | Self::AckTask { task } => check_id("task", task.as_str()),
            Self::GetAgents { after } => after.validate(),
            Self::GetHistory { agent, limit, .. } => {
                check_id("history agent", agent.as_str())?;
                check_page("history page", *limit, MAX_HISTORY_PAGE)
            }
            Self::GetTaskOutput { task, tail_lines } => {
                check_id("task output", task.as_str())?;
                check_page("task tail lines", *tail_lines, MAX_TASK_TAIL_LINES)
            }
            // Carries no caller input: it reads counters the daemon already owns.
            Self::RuntimeStats | Self::ContextBreakdown => Ok(()),
            Self::PruneContext { keep } => {
                check_count("kept context items", keep.len(), MAX_CONTEXT_ITEMS)?;
                keep.iter()
                    .try_for_each(|id| check_id("kept context item", id))
            }
            Self::ArchiveSession { session, .. } => check_id("archived session", session.as_str()),
            Self::PinSession { session, .. } => check_id("pinned session", session.as_str()),
            Self::BulkSessions { sessions, .. } => {
                check_count("bulk sessions", sessions.len(), MAX_BULK_SESSIONS)?;
                sessions
                    .iter()
                    .try_for_each(|id| check_id("bulk session", id.as_str()))
            }
            Self::ListSessions { limit, cwd, before } => {
                check_page("session page", *limit, MAX_SESSION_PAGE)?;
                check_cwd("session list cwd", cwd.as_deref())?;
                check_id(
                    "session cursor",
                    before.as_ref().map_or("", |c| c.id.as_str()),
                )
            }
            Self::DeleteSession { session } => check_id("deleted session", session.as_str()),
            Self::RemoteRenameDevice { device, name } => {
                check_id("remote device", device)?;
                check_chars("remote device name", name, REMOTE_DEVICE_NAME_MAX_CHARS)
            }
            Self::RemoteRevokeDevice { device } => check_id("remote device", device),
            Self::RenameSession { session, name } => {
                check_id("renamed session", session.as_str())?;
                check_chars(
                    "session name",
                    name.as_deref().unwrap_or(""),
                    TITLE_MAX_CHARS,
                )
            }
            Self::CloneSession { session, name, .. } => {
                check_id("cloned session", session.as_str())?;
                check_chars(
                    "session name",
                    name.as_deref().unwrap_or(""),
                    TITLE_MAX_CHARS,
                )
            }
            Self::SearchSessions { query, limit, cwd } => {
                check_chars("session search", query, QUERY_MAX_CHARS)?;
                check_page("session search hits", *limit, MAX_SESSION_SEARCH_HITS)?;
                check_cwd("session search cwd", cwd.as_deref())
            }
            Self::RestartMcpServer { server } | Self::SetMcpServerEnabled { server, .. } => {
                check_chars("mcp server", server, SERVER_NAME_MAX_CHARS)
            }
            Self::McpCli { session, op } => {
                check_id("mcp cli session", session.as_str())?;
                check_mcp_cli(op)
            }
            Self::GetMcpPrompt { server, name, args } => {
                check_chars("mcp server", server, SERVER_NAME_MAX_CHARS)?;
                check_chars("mcp prompt", name, PLUGIN_NAME_MAX_CHARS)?;
                check_args(args)
            }
            Self::RunPluginCommand { name, args } => {
                check_chars("plugin name", name, PLUGIN_NAME_MAX_CHARS)?;
                check_bytes("plugin args", args, ARGS_MAX_BYTES)
            }
            Self::BrowseMarketplace { source, query } => {
                check_chars("marketplace source", source, MARKETPLACE_SOURCE_MAX_CHARS)?;
                check_chars("marketplace query", query, QUERY_MAX_CHARS)
            }
            Self::InstallPlugin { source, name } => {
                check_chars("marketplace source", source, MARKETPLACE_SOURCE_MAX_CHARS)?;
                check_chars("plugin name", name, PLUGIN_NAME_MAX_CHARS)
            }
            Self::UninstallPlugin { name } => {
                check_chars("plugin name", name, PLUGIN_NAME_MAX_CHARS)
            }
            Self::AnswerQuestion { question, answer } => {
                check_id("answered question", question.as_str())?;
                if let Some(text) = &answer.free_text {
                    check_chars("typed answer", text, FREE_TEXT_MAX_CHARS)?;
                }
                Ok(())
            }
            Self::AddCronJob {
                name,
                schedule,
                prompt,
            } => {
                check_chars("cron name", name, NAME_MAX_CHARS)?;
                check_bytes("cron prompt", prompt, TEXT_MAX_CHARS)?;
                schedule.check_size()
            }
            Self::RemoveCronJob { id }
            | Self::SetCronEnabled { id, .. }
            | Self::RunCronJobNow { id } => check_id("cron job", id.as_str()),
            Self::StopMonitor { id } => check_id("monitor", id.as_str()),
            Self::Login { provider }
            | Self::CancelLogin { provider }
            | Self::RefreshRateLimits { provider }
            | Self::ResetCredits { provider }
            | Self::RedeemResetCredit { provider }
            | Self::SetAuthAccount { provider, .. } => {
                check_chars("provider", provider, PROVIDER_MAX_CHARS)
            }
            Self::SetApiKey {
                provider,
                key,
                extra,
                ..
            } => {
                check_chars("provider", provider, PROVIDER_MAX_CHARS)?;
                check_chars("api key", key, FREE_TEXT_MAX_CHARS)?;
                if extra.len() > 16 {
                    return Err(limit_error(
                        "extra fields",
                        extra.len(),
                        16,
                        LimitUnit::Items,
                    ));
                }
                for (k, v) in extra {
                    check_chars("extra key", k, PROVIDER_MAX_CHARS)?;
                    check_chars("extra value", v, FREE_TEXT_MAX_CHARS)?;
                }
                Ok(())
            }
            Self::Logout { provider, label } => {
                check_chars("provider", provider, PROVIDER_MAX_CHARS)?;
                check_chars(
                    "account label",
                    label.as_deref().unwrap_or(""),
                    TITLE_MAX_CHARS,
                )
            }
            Self::VoiceStart {
                model,
                language,
                prompt,
                ..
            } => {
                check_chars(
                    "voice model",
                    model.as_deref().unwrap_or(""),
                    TITLE_MAX_CHARS,
                )?;
                check_chars(
                    "voice language",
                    language.as_deref().unwrap_or(""),
                    VOICE_LANGUAGE_MAX_CHARS,
                )?;
                check_chars(
                    "voice prompt",
                    prompt.as_deref().unwrap_or(""),
                    VOICE_PROMPT_MAX_CHARS,
                )
            }
            Self::VoiceChunk {
                stream_id,
                pcm_base64,
            } => {
                check_id("voice stream id", stream_id)?;
                check_bytes("voice chunk", pcm_base64, VOICE_CHUNK_MAX_B64_BYTES)
            }
            Self::VoiceFinish { stream_id } | Self::VoiceCancel { stream_id } => {
                check_id("voice stream id", stream_id)
            }
            Self::GetUsageOverview { .. }
            | Self::ClearSessionPermissionGrants
            | Self::SetProfile { .. }
            | Self::ReloadPlugins => Ok(()),
            Self::GenerateMedia {
                prompt,
                model,
                size,
                aspect_ratio,
                reference_images,
                output_path,
                ..
            } => {
                check_bytes("media prompt", prompt, FREE_TEXT_MAX_CHARS * 4)?;
                check_chars(
                    "media model",
                    model.as_deref().unwrap_or(""),
                    TITLE_MAX_CHARS,
                )?;
                check_chars("media size", size.as_deref().unwrap_or(""), 32)?;
                check_chars(
                    "media aspect ratio",
                    aspect_ratio.as_deref().unwrap_or(""),
                    32,
                )?;
                if reference_images.len() > 8 {
                    return Err(LimitError {
                        field: "media reference images",
                        unit: LimitUnit::Items,
                        actual: reference_images.len(),
                        limit: 8,
                    });
                }
                for path in reference_images {
                    check_bytes("media reference image", path, PATH_MAX_BYTES)?;
                }
                check_bytes(
                    "media output path",
                    output_path.as_deref().unwrap_or(""),
                    PATH_MAX_BYTES,
                )
            }
            Self::ListMemories { query, cwd, .. } => {
                check_chars(
                    "memory query",
                    query.as_deref().unwrap_or(""),
                    TITLE_MAX_CHARS,
                )?;
                check_cwd("memory cwd", cwd.as_deref())
            }
            Self::SaveMemory {
                id,
                title,
                text,
                tags,
                cwd,
                ..
            } => {
                if let Some(id) = id {
                    check_id("memory id", id)?;
                }
                check_chars("memory title", title, 120)?;
                check_chars("memory text", text, 4000)?;
                if tags.len() > 16 {
                    return Err(LimitError {
                        field: "memory tags",
                        unit: LimitUnit::Items,
                        actual: tags.len(),
                        limit: 16,
                    });
                }
                for tag in tags {
                    check_chars("memory tag", tag, 64)?;
                }
                check_cwd("memory cwd", cwd.as_deref())
            }
            Self::DeleteMemory { id, cwd, .. } | Self::SetMemoryPinned { id, cwd, .. } => {
                check_id("memory id", id)?;
                check_cwd("memory cwd", cwd.as_deref())
            }
            Self::ListPermissionRules { cwd } => check_cwd("permission cwd", cwd.as_deref()),
            Self::MutatePermissionRule { rule, cwd, .. } => {
                check_chars("permission rule", rule, 512)?;
                check_cwd("permission cwd", cwd.as_deref())
            }
            Self::McpAuth { server }
            | Self::CancelMcpAuth { server }
            | Self::McpLogout { server } => check_id("mcp server", server),
        }
    }
}

fn check_id(field: &'static str, id: &str) -> Result<(), LimitError> {
    check_chars(field, id, ID_MAX_CHARS)
}

fn check_cwd(field: &'static str, cwd: Option<&std::path::Path>) -> Result<(), LimitError> {
    check_bytes(
        field,
        &cwd.map(|c| c.to_string_lossy()).unwrap_or_default(),
        PATH_MAX_BYTES,
    )
}

fn check_page(field: &'static str, requested: u32, max: u32) -> Result<(), LimitError> {
    if requested > max {
        return Err(limit_error(
            field,
            requested as usize,
            max as usize,
            LimitUnit::Items,
        ));
    }
    Ok(())
}

fn check_mcp_cli(op: &crate::mcp_cli::McpCliOp) -> Result<(), LimitError> {
    use crate::mcp_cli::{MCP_CLI_ARGS_MAX_BYTES, McpCliOp};
    match op {
        McpCliOp::List => Ok(()),
        McpCliOp::Describe { server, tool } => {
            check_chars("mcp server", server, SERVER_NAME_MAX_CHARS)?;
            check_chars(
                "mcp tool",
                tool.as_deref().unwrap_or(""),
                PLUGIN_NAME_MAX_CHARS,
            )
        }
        McpCliOp::Call { server, tool, args } => {
            check_chars("mcp server", server, SERVER_NAME_MAX_CHARS)?;
            check_chars("mcp tool", tool, PLUGIN_NAME_MAX_CHARS)?;
            // `Value::to_string` cannot fail; the bound is on the wire size.
            check_bytes(
                "mcp tool arguments",
                &args.to_string(),
                MCP_CLI_ARGS_MAX_BYTES,
            )
        }
    }
}

/// A lowercase hex SHA-256: 64 characters, nothing else.
fn check_sha256(field: &'static str, hash: &str) -> Result<(), LimitError> {
    if hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Ok(());
    }
    Err(limit_error(field, hash.len(), 64, LimitUnit::Chars))
}

/// Hold a byte count to `max`.
fn check_size(field: &'static str, value: u64, max: u64) -> Result<(), LimitError> {
    if value > max {
        return Err(limit_error(
            field,
            usize::try_from(value).unwrap_or(usize::MAX),
            usize::try_from(max).unwrap_or(usize::MAX),
            LimitUnit::Bytes,
        ));
    }
    Ok(())
}

fn check_args(args: &BTreeMap<String, String>) -> Result<(), LimitError> {
    let total: usize = args
        .iter()
        .map(|(key, value)| key.len() + value.len())
        .sum();
    if total > ARGS_MAX_BYTES {
        return Err(limit_error(
            "mcp prompt args",
            total,
            ARGS_MAX_BYTES,
            LimitUnit::Bytes,
        ));
    }
    Ok(())
}
