//! Type conversions between `pled-harness-types` / client errors and UniFFI DTOs.

use pled_harness_client::{ClientError, ClientEvent};
use pled_harness_remote_client::RemoteClientError;
use pled_harness_types::model::ModelInfo;
use pled_harness_types::question::{Question, QuestionAnswer};
use pled_harness_types::state::{
    PermissionDecision, PermissionRequest, RiskLevel, SessionMeta, TaskInfo, TaskStatus,
};
use pled_harness_types::transcript::{ToolStatus, TranscriptItem, TranscriptKind};
use pled_harness_types::{AuthState, ProviderAuthInfo, SessionSnapshot, SessionStatusKind};

use crate::types::{
    RcAuthInfo, RcConnectionState, RcError, RcModelInfo, RcPermissionDecision, RcPermissionRequest,
    RcQuestionAnswer, RcQuestionOption, RcQuestionRequest, RcSessionMeta, RcSnapshot, RcTaskInfo,
    RcTranscriptItem,
};

pub fn map_client_err(err: ClientError) -> RcError {
    match err {
        ClientError::Disconnected => RcError::NotConnected,
        ClientError::Daemon(reason) => RcError::Daemon { reason },
        ClientError::Protocol { daemon, client } => RcError::Protocol {
            reason: format!("daemon speaks {daemon}, client speaks {client}"),
        },
        ClientError::Io(err) => RcError::Io {
            reason: err.to_string(),
        },
        ClientError::Json(err) => RcError::Protocol {
            reason: err.to_string(),
        },
        ClientError::Connect { path, source } => RcError::Io {
            reason: format!("{}: {source}", path.display()),
        },
        ClientError::Spawn(reason) => RcError::Unexpected { reason },
        ClientError::OutdatedDaemonBusy(change) => RcError::Protocol {
            reason: change.to_string(),
        },
        ClientError::StaleSession => RcError::Protocol {
            reason: "stale session".to_string(),
        },
        ClientError::InvalidSequenceRequest { request } => RcError::InvalidArgument {
            reason: format!("invalid sequence request: {request}"),
        },
        ClientError::Timeout(op) => RcError::Remote {
            reason: format!("timed out waiting for {op}"),
        },
        ClientError::HandshakeTimeout(op) => RcError::Remote {
            reason: format!("handshake timed out: {op}"),
        },
        ClientError::FusionRejected(reason) => RcError::Daemon {
            reason: format!("{reason:?}"),
        },
        ClientError::NoModel => RcError::Daemon {
            reason: "no model configured".to_string(),
        },
        ClientError::UnexpectedReply { request, reply } => RcError::Protocol {
            reason: format!("unexpected reply to {request}: {reply}"),
        },
    }
}

pub fn map_remote_client_err(err: RemoteClientError) -> RcError {
    match err {
        RemoteClientError::Remote(err) => RcError::Remote {
            reason: err.to_string(),
        },
        RemoteClientError::Client(err) => map_client_err(err),
        RemoteClientError::NotPaired(path) => RcError::NotPaired {
            host: path.display().to_string(),
        },
    }
}

pub fn session_status_str(status: SessionStatusKind) -> String {
    match status {
        SessionStatusKind::Working => "working",
        SessionStatusKind::NeedsInput => "needs_input",
        SessionStatusKind::Done => "done",
        SessionStatusKind::Idle => "idle",
    }
    .to_owned()
}

pub fn snapshot_status_str(snap: &SessionSnapshot) -> String {
    if !snap.pending_permissions.is_empty() || !snap.pending_questions.is_empty() {
        "needs_input".to_owned()
    } else if snap.turn_active {
        "working".to_owned()
    } else {
        "idle".to_owned()
    }
}

pub fn to_session_meta(meta: &SessionMeta, status: Option<&str>) -> RcSessionMeta {
    RcSessionMeta {
        id: meta.id.as_str().to_owned(),
        name: meta.name.clone(),
        title: meta.title(),
        cwd: meta.cwd.to_string_lossy().into_owned(),
        git_branch: meta.git_branch.clone(),
        git_dirty: meta.git_dirty,
        created_at_ms: meta.created_at_ms,
        updated_at_ms: meta.updated_at_ms,
        provider: meta.model.provider.clone(),
        model: meta.model.model.clone(),
        effort: meta.effort.as_str().to_owned(),
        mode: meta.mode.as_str().to_owned(),
        first_prompt: meta.first_prompt.clone(),
        pinned: meta.pinned,
        parent_session: meta
            .parent_session
            .as_ref()
            .map(|id| id.as_str().to_owned()),
        branched_from_seq: meta.branched_from_seq,
        status: status.unwrap_or("idle").to_owned(),
    }
}

pub fn to_permission_request(req: &PermissionRequest) -> RcPermissionRequest {
    RcPermissionRequest {
        id: req.id.as_str().to_owned(),
        agent: req.agent.as_str().to_owned(),
        agent_name: req.agent_name.clone(),
        call_id: req.call_id.as_str().to_owned(),
        tool: req.tool.clone(),
        title: req.title.clone(),
        detail: req.detail.clone(),
        risk: req.risk.map(|risk| match risk {
            RiskLevel::Safe => "safe".to_owned(),
            RiskLevel::Low => "low".to_owned(),
            RiskLevel::Confirm => "confirm".to_owned(),
            RiskLevel::Catastrophic => "catastrophic".to_owned(),
        }),
        created_at_ms: req.created_at_ms,
        project_rule: req.project_rule.clone(),
    }
}

pub fn from_permission_decision(decision: RcPermissionDecision) -> PermissionDecision {
    match decision {
        RcPermissionDecision::AllowOnce => PermissionDecision::AllowOnce,
        RcPermissionDecision::AllowSession => PermissionDecision::AllowSession,
        RcPermissionDecision::AllowProject => PermissionDecision::AllowProject,
        RcPermissionDecision::Deny => PermissionDecision::Deny,
    }
}

pub fn to_question_request(question: &Question) -> RcQuestionRequest {
    RcQuestionRequest {
        id: question.id.as_str().to_owned(),
        agent: question.agent.as_str().to_owned(),
        agent_name: question.agent_name.clone(),
        call_id: question.call_id.as_str().to_owned(),
        header: question.header.clone(),
        question: question.question.clone(),
        options: question
            .options
            .iter()
            .map(|option| RcQuestionOption {
                label: option.label.clone(),
                description: option.description.clone(),
                recommended: option.recommended,
            })
            .collect(),
        multi_select: question.multi_select,
        created_at_ms: question.created_at_ms,
    }
}

pub fn from_question_answer(answer: RcQuestionAnswer) -> QuestionAnswer {
    QuestionAnswer {
        selected: answer.selected.into_iter().map(|i| i as usize).collect(),
        free_text: answer.free_text,
        cancelled: answer.cancelled,
    }
}

pub fn to_model_info(info: &ModelInfo) -> RcModelInfo {
    let supported_efforts = info
        .supported_efforts
        .as_ref()
        .map(|list| list.iter().map(|e| e.as_str().to_owned()).collect())
        .unwrap_or_default();
    RcModelInfo {
        provider: info.route.provider.clone(),
        model: info.route.model.clone(),
        display_name: info.display_name.clone(),
        context_window: info.context_window.unwrap_or(0),
        supports_images: info.supports_vision,
        supports_reasoning: info.supports_reasoning,
        supported_efforts,
        available: true,
    }
}

pub fn to_task_info(task: &TaskInfo) -> RcTaskInfo {
    RcTaskInfo {
        id: task.id.as_str().to_owned(),
        session: task.session.as_str().to_owned(),
        owner: task.owner.as_str().to_owned(),
        label: task.label.clone(),
        command: task.command.clone(),
        cwd: task.cwd.to_string_lossy().into_owned(),
        status: match task.status {
            TaskStatus::Running => "running".to_owned(),
            TaskStatus::Completed => "completed".to_owned(),
            TaskStatus::Failed => "failed".to_owned(),
            TaskStatus::Killed => "killed".to_owned(),
        },
        backgrounded: task.backgrounded,
        exit_code: task.exit_code,
        started_at_ms: task.started_at_ms,
        ended_at_ms: task.ended_at_ms,
        percent: task.progress.as_ref().and_then(|p| p.percent_known()),
        progress_message: task.progress.as_ref().and_then(|p| p.message.clone()),
        warnings: task.warnings,
        errors: task.errors,
        output_bytes: task.output_bytes,
        acked: task.acked,
        timed_out: task.timed_out,
    }
}

pub fn to_auth_info(info: &ProviderAuthInfo) -> RcAuthInfo {
    let (state, reason) = match &info.state {
        AuthState::Configured => ("configured".to_owned(), None),
        AuthState::NeedsAttention { reason } => {
            ("needs_attention".to_owned(), Some(reason.clone()))
        }
        AuthState::NotConfigured => ("not_configured".to_owned(), None),
    };
    RcAuthInfo {
        id: info.id.clone(),
        display_name: info.display_name.clone(),
        auth_kind: info.auth_kind.clone(),
        detail: info.detail.clone(),
        recommended: info.recommended,
        state,
        reason,
        accounts: info.accounts.clone(),
        active: info.active.clone(),
    }
}

pub fn to_transcript_item(item: &TranscriptItem) -> RcTranscriptItem {
    let json = serde_json::to_string(item).unwrap_or_default();
    let (
        kind,
        text,
        complete,
        call_id,
        tool_name,
        title,
        status,
        duration_ms,
        exit_code,
        truncated,
    ) = match &item.kind {
        TranscriptKind::User { text } => (
            "user",
            text.clone(),
            true,
            None,
            None,
            None,
            None,
            None,
            None,
            false,
        ),
        TranscriptKind::Assistant { text, complete } => (
            "assistant",
            text.clone(),
            *complete,
            None,
            None,
            None,
            None,
            None,
            None,
            false,
        ),
        TranscriptKind::Reasoning { text, complete } => (
            "reasoning",
            text.clone(),
            *complete,
            None,
            None,
            None,
            None,
            None,
            None,
            false,
        ),
        TranscriptKind::ToolCall {
            call_id,
            name,
            title,
            status,
            preview,
            duration_ms,
            ..
        } => (
            "tool_call",
            preview.clone(),
            !matches!(status, ToolStatus::Running),
            Some(call_id.as_str().to_owned()),
            Some(name.clone()),
            Some(title.clone()),
            Some(match status {
                ToolStatus::Running => "running".to_owned(),
                ToolStatus::Ok => "ok".to_owned(),
                ToolStatus::Error => "error".to_owned(),
                ToolStatus::Backgrounded => "backgrounded".to_owned(),
                ToolStatus::Denied => "denied".to_owned(),
            }),
            *duration_ms,
            None,
            false,
        ),
        TranscriptKind::Notice { text, .. } => (
            "notice",
            text.clone(),
            true,
            None,
            None,
            None,
            None,
            None,
            None,
            false,
        ),
        TranscriptKind::Permission(req) => (
            "permission",
            req.detail.clone(),
            false,
            Some(req.call_id.as_str().to_owned()),
            Some(req.tool.clone()),
            Some(req.title.clone()),
            None,
            None,
            None,
            false,
        ),
        TranscriptKind::Question { question, .. } => (
            "question",
            question.question.clone(),
            false,
            Some(question.call_id.as_str().to_owned()),
            None,
            Some(question.header.clone()),
            None,
            None,
            None,
            false,
        ),
        TranscriptKind::Images { .. } => (
            "images",
            String::new(),
            true,
            None,
            None,
            None,
            None,
            None,
            None,
            false,
        ),
        TranscriptKind::Files { .. } => (
            "files",
            String::new(),
            true,
            None,
            None,
            None,
            None,
            None,
            None,
            false,
        ),
        TranscriptKind::BashCommand {
            command,
            output,
            exit_code,
            truncated,
        } => (
            "bash_command",
            output.clone(),
            true,
            None,
            Some("bash".to_owned()),
            Some(command.clone()),
            None,
            None,
            *exit_code,
            *truncated,
        ),
        TranscriptKind::AgentMessage {
            subagent_name,
            text,
            ..
        } => (
            "agent_message",
            text.clone(),
            true,
            None,
            None,
            Some(subagent_name.clone()),
            None,
            None,
            None,
            false,
        ),
    };
    RcTranscriptItem {
        seq: item.seq,
        agent: item.agent.as_str().to_owned(),
        ts_ms: item.ts_ms,
        kind: kind.to_owned(),
        text,
        complete,
        call_id,
        tool_name,
        title,
        status,
        duration_ms,
        exit_code,
        truncated,
        json,
    }
}

pub fn to_snapshot(connection: RcConnectionState, snap: &SessionSnapshot) -> RcSnapshot {
    let status = snapshot_status_str(snap);
    RcSnapshot {
        connection,
        meta: Some(to_session_meta(&snap.meta, Some(&status))),
        transcript: snap.transcript.iter().map(to_transcript_item).collect(),
        has_more_history: snap.has_more_history,
        pending_permissions: snap
            .pending_permissions
            .iter()
            .map(to_permission_request)
            .collect(),
        pending_questions: snap
            .pending_questions
            .iter()
            .map(to_question_request)
            .collect(),
        tasks: snap.tasks.iter().map(to_task_info).collect(),
        turn_active: snap.turn_active,
        seq: snap.seq,
    }
}

pub fn connection_state_from_event(
    host_name: &str,
    machine_name: Option<String>,
    event: &ClientEvent,
) -> Option<RcConnectionState> {
    match event {
        ClientEvent::Connected { daemon_version, .. } => Some(RcConnectionState::Connected {
            host_name: host_name.to_owned(),
            machine_name,
            daemon_version: daemon_version.clone(),
        }),
        ClientEvent::Disconnected { reason, .. } => Some(RcConnectionState::Disconnected {
            reason: Some(reason.clone()),
        }),
        ClientEvent::Reconnecting { attempt, .. } => Some(RcConnectionState::Reconnecting {
            host_name: host_name.to_owned(),
            attempt: *attempt,
        }),
        ClientEvent::AttachFailed { .. }
        | ClientEvent::Snapshot { .. }
        | ClientEvent::ResyncNeeded { .. }
        | ClientEvent::Event { .. } => None,
    }
}
