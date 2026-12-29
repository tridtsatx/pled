//! Request, reply and event round trips, compatibility and validation.

use std::collections::BTreeMap;

use super::*;
use crate::ids::{AgentId, CallId, CronJobId, MonitorId, PermissionId, TaskId, TurnId};
use crate::message::ImageSource;
use crate::path_read::MAX_STAT_PATHS;
use crate::question::FREE_TEXT_MAX_CHARS;
use crate::remote::REMOTE_DEVICE_NAME_MAX_CHARS;
use crate::schedule::{CronJob, CronSchedule};
use crate::state::{
    AgentInfo, ID_MAX_CHARS, NAME_MAX_CHARS, PATH_MAX_BYTES, PermissionDecision, Plan, SessionMeta,
    TITLE_MAX_CHARS, ToastLevel, UsageTotals,
};
use crate::transcript::TranscriptItem;

#[test]
fn envelope_flattens_request() {
    let env = Envelope {
        id: 7,
        req: Request::UserMessage {
            text: "hi".into(),
            attachments: Vec::new(),
            files: Vec::new(),
            images: Vec::new(),
            message_id: Some("msg-envelope".into()),
        },
    };
    let json = serde_json::to_value(&env).unwrap();
    assert_eq!(json["id"], 7);
    assert_eq!(json["type"], "user_message");
    assert_eq!(json["text"], "hi");
    assert_eq!(json["message_id"], "msg-envelope");
    let back: Envelope = serde_json::from_value(json).unwrap();
    assert_eq!(back, env);
}

/// The ten requests that used to carry a bare newtype/`bool`/enum now name
/// their one field: serde rejects a content tag on a scalar, so a client of
/// this build must round-trip each through the wire and keep the value.
#[test]
fn struct_requests_round_trip_with_field_names() {
    let cases = [
        (
            Request::SetEffort {
                effort: Effort::XHigh,
            },
            "set_effort",
            "effort",
            serde_json::json!("xhigh"),
        ),
        (
            Request::SetMode { mode: Mode::Plan },
            "set_mode",
            "mode",
            serde_json::json!("plan"),
        ),
        (
            Request::SetZdr { enabled: true },
            "set_zdr",
            "enabled",
            serde_json::json!(true),
        ),
        (
            Request::StopAgent {
                agent: AgentId::new("agt_1"),
            },
            "stop_agent",
            "agent",
            serde_json::json!("agt_1"),
        ),
        (
            Request::KillTask {
                task: TaskId::new("tsk_1"),
            },
            "kill_task",
            "task",
            serde_json::json!("tsk_1"),
        ),
        (
            Request::AckTask {
                task: TaskId::new("tsk_2"),
            },
            "ack_task",
            "task",
            serde_json::json!("tsk_2"),
        ),
        (
            Request::RemoveCronJob {
                id: CronJobId::new("cron_1"),
            },
            "remove_cron_job",
            "id",
            serde_json::json!("cron_1"),
        ),
        (
            Request::RunCronJobNow {
                id: CronJobId::new("cron_2"),
            },
            "run_cron_job_now",
            "id",
            serde_json::json!("cron_2"),
        ),
        (
            Request::StopMonitor {
                id: MonitorId::new("mon_1"),
            },
            "stop_monitor",
            "id",
            serde_json::json!("mon_1"),
        ),
    ];
    for (req, tag, field, value) in cases {
        let line = serde_json::to_string(&req).unwrap_or_else(|e| panic!("{}: {e}", req.name()));
        assert!(line.contains(&format!("\"type\":\"{tag}\"")), "{line}");
        let json: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(json[field], value, "{tag} must carry its field by name");
        let back: Request =
            serde_json::from_str(&line).unwrap_or_else(|e| panic!("{}: {e}", req.name()));
        assert_eq!(back, req, "{tag} round trip");
        assert!(req.validate().is_ok(), "{tag} validates");
    }
}

#[test]
fn server_message_round_trip() {
    let msg = ServerMessage::Event {
        seq: 1,
        event: Event::Toast {
            level: ToastLevel::Success,
            title: "cargo build".into(),
            detail: Some("3m02s".into()),
        },
    };
    let line = serde_json::to_string(&msg).unwrap();
    assert!(line.contains("\"channel\":\"event\""));
    let back: ServerMessage = serde_json::from_str(&line).unwrap();
    assert_eq!(back, msg);
    let reply = ServerMessage::Reply {
        id: 1,
        reply: Reply::Sessions {
            sessions: Vec::new(),
            cwd: Some(PathBuf::from("/w")),
            before: None,
            next: Some(SessionCursor {
                updated_at_ms: 7,
                id: SessionId::new("ses_1"),
            }),
        },
    };
    let back: ServerMessage =
        serde_json::from_str(&serde_json::to_string(&reply).unwrap()).unwrap();
    assert_eq!(back, reply);
    let resync = ServerMessage::Resync {
        current_seq: Some(9),
    };
    let line = serde_json::to_string(&resync).unwrap();
    assert!(line.contains("\"channel\":\"resync\""));
    assert!(line.contains("\"current_seq\":9"));
    assert_eq!(
        serde_json::from_str::<ServerMessage>(&line).unwrap(),
        resync
    );
    let minimal = ServerMessage::Resync { current_seq: None };
    let line = serde_json::to_string(&minimal).unwrap();
    assert_eq!(line, r#"{"channel":"resync"}"#);
    assert_eq!(
        serde_json::from_str::<ServerMessage>(&line).unwrap(),
        minimal
    );
}

#[test]
fn detach_turn_protocol_round_trip() {
    let env = Envelope {
        id: 42,
        req: Request::DetachTurn,
    };
    let json = serde_json::to_string(&env).unwrap();
    assert!(json.contains("\"type\":\"detach_turn\""));
    let back: Envelope = serde_json::from_str(&json).unwrap();
    assert_eq!(back, env);

    let sub_id = AgentId::new("agt_test123");
    let reply_msg = ServerMessage::Reply {
        id: 42,
        reply: Reply::TurnDetached {
            agent: sub_id.clone(),
        },
    };
    let line = serde_json::to_string(&reply_msg).unwrap();
    assert!(line.contains("\"type\":\"turn_detached\""));
    assert!(line.contains("\"agent\":\"agt_test123\""));
    let back_reply: ServerMessage = serde_json::from_str(&line).unwrap();
    assert_eq!(back_reply, reply_msg);
}

#[test]
fn clear_context_protocol_round_trip() {
    let env = Envelope {
        id: 5,
        req: Request::ClearContext,
    };
    assert_eq!(env.req.name(), "clear_context");
    assert!(env.req.validate().is_ok());
    let json = serde_json::to_string(&env).unwrap();
    assert!(json.contains("\"type\":\"clear_context\""));
    assert_eq!(serde_json::from_str::<Envelope>(&json).unwrap(), env);

    let event = ServerMessage::Event {
        seq: 3,
        event: Event::ContextCleared,
    };
    let line = serde_json::to_string(&event).unwrap();
    assert!(line.contains("\"type\":\"context_cleared\""));
    assert_eq!(serde_json::from_str::<ServerMessage>(&line).unwrap(), event);
    assert!(!Event::ContextCleared.is_global());
}

#[test]
fn user_message_with_images_round_trip() {
    let env = Envelope {
        id: 9,
        req: Request::UserMessage {
            text: "what is this".into(),
            images: vec![
                crate::message::ImageSource::Path(std::path::PathBuf::from("/tmp/p.png")),
                crate::message::ImageSource::Bytes {
                    mime: "image/png".into(),
                    data: vec![7, 8],
                },
            ],
            message_id: Some("msg-images".into()),
            attachments: Vec::new(),
            files: Vec::new(),
        },
    };
    let json = serde_json::to_value(&env).unwrap();
    assert_eq!(json["type"], "user_message");
    assert_eq!(json["images"].as_array().unwrap().len(), 2);
    assert_eq!(json["message_id"], "msg-images");
    let back: Envelope = serde_json::from_value(json).unwrap();
    assert_eq!(back, env);

    // Backwards compatible: a client that sends no `images` key still loads.
    let env: Envelope = serde_json::from_value(serde_json::json!({
        "id": 10,
        "type": "user_message",
        "text": "hi",
    }))
    .unwrap();
    assert_eq!(
        env.req,
        Request::UserMessage {
            text: "hi".into(),
            images: Vec::new(),
            message_id: None,
            attachments: Vec::new(),
            files: Vec::new(),
        }
    );
    let json = serde_json::to_value(&env).unwrap();
    assert!(json.get("message_id").is_none());
}

#[test]
fn interrupt_all_round_trip() {
    let env = Envelope {
        id: 11,
        req: Request::InterruptAll,
    };
    let json = serde_json::to_string(&env).unwrap();
    assert!(json.contains("\"type\":\"interrupt_all\""));
    let back: Envelope = serde_json::from_str(&json).unwrap();
    assert_eq!(back, env);
}

#[test]
fn session_snapshot_optional_turn_fences_are_wire_compatible() {
    let snapshot = SessionSnapshot {
        meta: SessionMeta {
            created_at_ms: 1,
            updated_at_ms: 1,
            effort: Effort::Low,
            mode: Mode::Build,
            ..SessionMeta::new(
                SessionId::new("ses_snapshot"),
                PathBuf::from("/tmp"),
                ModelRoute::new("mock", "model"),
            )
        },
        agents: Vec::new(),
        next_agent: None,
        plan: Plan::default(),
        tasks: Vec::new(),
        usage: UsageTotals::default(),
        transcript: Vec::new(),
        has_more_history: false,
        pending_permissions: Vec::new(),
        pending_questions: Vec::new(),
        turn_active: false,
        active_turn: None,
        terminal_turn: None,
        terminal_error: None,
        cron_jobs: Vec::new(),
        monitors: Vec::new(),
        instructions: Default::default(),
        seq: 1,
    };
    let mut value = serde_json::to_value(&snapshot).unwrap();
    assert!(value.get("next_agent").is_none());
    assert!(value.get("active_turn").is_none());
    assert!(value.get("terminal_turn").is_none());
    assert!(value.get("terminal_error").is_none());
    let object = value.as_object_mut().unwrap();
    object.remove("active_turn");
    object.remove("terminal_turn");
    object.remove("terminal_error");
    let legacy: SessionSnapshot = serde_json::from_value(value).unwrap();
    assert_eq!(legacy.next_agent, None);
    assert_eq!(legacy.active_turn, None);
    assert_eq!(legacy.terminal_turn, None);
    assert_eq!(legacy.terminal_error, None);

    let turn = TurnId::new("trn_snapshot");
    let snapshot = SessionSnapshot {
        active_turn: Some(turn.clone()),
        terminal_turn: Some(turn.clone()),
        terminal_error: Some("failed".into()),
        ..snapshot
    };
    let value = serde_json::to_value(snapshot).unwrap();
    assert_eq!(value["active_turn"], "trn_snapshot");
    assert_eq!(value["terminal_turn"], "trn_snapshot");
    assert_eq!(value["terminal_error"], "failed");
}

#[test]
fn agent_pages_preserve_the_cursor_class_and_id() {
    let mut snap = snapshot();
    let mut child = AgentInfo {
        id: AgentId::new("agt_2"),
        kind: crate::state::AgentKind::Sub,
        ..agent_info()
    };
    snap.agents.push(child.clone());
    snap.next_agent = Some(AgentCursor {
        live: true,
        id: child.id.clone(),
    });
    let wire = serde_json::to_value(&snap).unwrap();
    let request = Request::GetAgents {
        after: snap.next_agent.unwrap(),
    };
    assert_eq!(request.name(), "get_agents");
    request.validate().unwrap();
    let env = serde_json::json!({"id": 7, "type": "get_agents", "after": wire["next_agent"]});
    assert_eq!(
        serde_json::from_value::<Envelope>(env).unwrap().req,
        request
    );

    child.id = AgentId::new("agt_3");
    child.status = crate::state::AgentStatus::Finished;
    let page = Reply::Agents {
        next: Some(AgentCursor {
            live: false,
            id: child.id.clone(),
        }),
        agents: vec![child],
    };
    let wire = serde_json::to_value(&page).unwrap();
    assert_eq!(wire["type"], "agents");
    assert_eq!(
        wire["next"],
        serde_json::json!({"live": false, "id": "agt_3"})
    );
    assert_eq!(serde_json::from_value::<Reply>(wire).unwrap(), page);
}

#[test]
fn close_session_round_trip() {
    let env = Envelope {
        id: 14,
        req: Request::CloseSession,
    };
    let json = serde_json::to_string(&env).unwrap();
    assert!(json.contains("\"type\":\"close_session\""));
    assert_eq!(serde_json::from_str::<Envelope>(&json).unwrap(), env);
}

#[test]
fn explain_permission_round_trip() {
    let env = Envelope {
        id: 13,
        req: Request::ExplainPermission {
            permission: PermissionId::new("perm_42"),
        },
    };
    let json = serde_json::to_string(&env).unwrap();
    assert!(json.contains("\"type\":\"explain_permission\""));
    assert!(json.contains("\"permission\":\"perm_42\""));
    let back: Envelope = serde_json::from_str(&json).unwrap();
    assert_eq!(back, env);
}

#[test]
fn permission_explained_round_trip() {
    let event = Event::PermissionExplained {
        permission: PermissionId::new("perm_7"),
        text: "Deletes files recursively.".to_string(),
        level: Some(ExplainLevel::High),
    };
    let json = serde_json::to_value(&event).unwrap();
    assert_eq!(json["type"], "permission_explained");
    assert_eq!(json["level"], "high");
    let back: Event = serde_json::from_value(json).unwrap();
    assert_eq!(back, event);

    // A missing level stays absent on the wire and reads back as `None`.
    let event = Event::PermissionExplained {
        permission: PermissionId::new("perm_8"),
        text: "explain unavailable under zero-data-retention".to_string(),
        level: None,
    };
    let json = serde_json::to_value(&event).unwrap();
    assert!(json.get("level").is_none());
    let back: Event = serde_json::from_value(json).unwrap();
    assert_eq!(back, event);
}

#[test]
fn session_status_round_trip() {
    for status in [
        SessionStatusKind::Idle,
        SessionStatusKind::Working,
        SessionStatusKind::NeedsInput,
        SessionStatusKind::Done,
    ] {
        let event = Event::SessionStatus {
            session: SessionId::new("ses_test1"),
            status,
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "session_status");
        assert_eq!(json["session"], "ses_test1");
        let back: Event = serde_json::from_value(json).unwrap();
        assert_eq!(back, event);
    }
    // The wire names are snake_case and stable.
    let json = serde_json::to_value(Event::SessionStatus {
        session: SessionId::new("ses_x"),
        status: SessionStatusKind::NeedsInput,
    })
    .unwrap();
    assert_eq!(json["status"], "needs_input");
}

#[test]
fn attach_new_keeps_legacy_wire_shape() {
    let env = Envelope {
        id: 17,
        req: Request::Attach(Attach::New {
            cwd: PathBuf::from("/tmp/project"),
            model: None,
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        }),
    };
    let json = serde_json::to_value(&env).unwrap();
    assert_eq!(json["id"], 17);
    assert_eq!(json["type"], "attach");
    assert_eq!(json["kind"], "new");
    assert_eq!(json["cwd"], "/tmp/project");
    assert!(json.get("session").is_none());
    assert_eq!(serde_json::from_value::<Envelope>(json).unwrap(), env);
}

#[test]
fn set_api_key_without_new_account_keeps_replacing() {
    let legacy = serde_json::json!({"type": "set_api_key", "provider": "zai", "key": "k"});
    assert_eq!(
        serde_json::from_value::<Request>(legacy).unwrap(),
        Request::SetApiKey {
            provider: "zai".into(),
            key: "k".into(),
            new_account: false,
            extra: BTreeMap::new(),
        }
    );
}

#[test]
fn attach_idempotency_wrapper_is_wire_compatible() {
    let env = AttachEnvelope::new(
        18,
        Attach::New {
            cwd: PathBuf::from("/tmp/project"),
            model: None,
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        },
        "logical-attach-1",
    );
    let json = serde_json::to_value(&env).unwrap();
    assert_eq!(json["id"], 18);
    assert_eq!(json["type"], "attach");
    assert_eq!(json["kind"], "new");
    assert_eq!(json["idempotency_key"], "logical-attach-1");
    assert_eq!(
        serde_json::from_value::<AttachEnvelope>(json.clone()).unwrap(),
        env
    );
    assert_eq!(
        serde_json::from_value::<Envelope>(json).unwrap(),
        env.envelope
    );

    let legacy = serde_json::json!({
        "id": 19,
        "type": "attach",
        "kind": "latest",
        "cwd": "/tmp/project"
    });
    let legacy: AttachEnvelope = serde_json::from_value(legacy).unwrap();
    assert_eq!(legacy.idempotency_key, None);
}

#[test]
fn explain_level_parses_all_variants() {
    assert_eq!(ExplainLevel::parse("none"), Some(ExplainLevel::None));
    assert_eq!(ExplainLevel::parse("low"), Some(ExplainLevel::Low));
    assert_eq!(ExplainLevel::parse("Medium"), Some(ExplainLevel::Medium));
    assert_eq!(ExplainLevel::parse(" HIGH "), Some(ExplainLevel::High));
    assert_eq!(
        ExplainLevel::parse("catastrophic"),
        Some(ExplainLevel::Catastrophic)
    );
    assert_eq!(ExplainLevel::parse("bogus"), None);
    assert_eq!(ExplainLevel::parse(""), None);
}

#[test]
fn requests_a_client_can_send_validate() {
    let cases = [
        Request::Hello(ClientHello {
            client_id: ClientId::new("cli_1"),
            app_version: "1.1.0".into(),
            protocol: PROTOCOL_VERSION,
            frontend: Some(ClientFrontend::Gui),
        }),
        Request::Attach(Attach::New {
            cwd: PathBuf::from("/tmp/project"),
            model: Some(ModelRoute::new("mock", "model")),
            effort: Some(Effort::High),
            mode: Some(Mode::Build),
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        }),
        Request::Attach(Attach::Resume {
            session: SessionId::new("pled-12345678-abcd"),
        }),
        Request::UserMessage {
            text: "hi".into(),
            images: vec![ImageSource::Path(PathBuf::from("/tmp/p.png"))],
            message_id: Some("msg-1".into()),
            attachments: Vec::new(),
            files: Vec::new(),
        },
        Request::GetHistory {
            agent: AgentId::main(),
            before_seq: None,
            limit: MAX_HISTORY_PAGE,
        },
        Request::GetTaskOutput {
            task: TaskId::new("tsk_1"),
            tail_lines: MAX_TASK_TAIL_LINES,
        },
        Request::ListSessions {
            limit: 0,
            cwd: None,
            before: None,
        },
        Request::DeleteSession {
            session: SessionId::new("ses_1"),
        },
        Request::PinSession {
            session: SessionId::new("ses_1"),
            pinned: true,
        },
        Request::BulkSessions {
            sessions: vec![SessionId::new("ses_1"), SessionId::new("ses_2")],
            op: BulkSessionOp::Archive,
        },
        Request::RenameSession {
            session: SessionId::new("ses_1"),
            name: Some("socket race".into()),
        },
        Request::CloneSession {
            session: SessionId::new("ses_1"),
            upto_item_seq: Some(12),
            exclusive: true,
            name: Some("branch".into()),
        },
        Request::SearchSessions {
            query: "socket race".into(),
            limit: MAX_SESSION_SEARCH_HITS,
            cwd: Some(PathBuf::from("/w")),
        },
        Request::Login {
            provider: "mock".into(),
        },
        Request::CancelLogin {
            provider: "devin".into(),
        },
        Request::RefreshRateLimits {
            provider: "opencode-go".into(),
        },
        Request::ResetCredits {
            provider: "openai".into(),
        },
        Request::RedeemResetCredit {
            provider: "openai".into(),
        },
        Request::SetApiKey {
            provider: "opencode-go".into(),
            key: "sk-test-123".into(),
            new_account: true,
            extra: BTreeMap::new(),
        },
        Request::SteerAgent {
            agent: AgentId::new("agt_child"),
            text: "go on".into(),
            resume_stopped: false,
        },
        Request::GetToolCall {
            agent: AgentId::main(),
            call_id: CallId::new("call_1"),
        },
        Request::ReadToolOutput {
            agent: AgentId::main(),
            call_id: CallId::new("call_1"),
            offset: 65_536,
            max_bytes: MAX_TOOL_OUTPUT_PAGE_BYTES,
        },
        Request::StatPaths {
            paths: vec!["src/main.rs".into(), "pled://file//tmp/report.html".into()],
        },
        Request::ReadPath {
            path: "src/main.rs".into(),
            offset: TOOL_OUTPUT_TAIL,
            max_bytes: 0,
            image: false,
        },
        Request::ReadPath {
            path: "out/shot.png".into(),
            offset: 0,
            max_bytes: 0,
            image: true,
        },
        Request::GetMcpPrompt {
            server: "files".into(),
            name: "read".into(),
            args: BTreeMap::from([("path".to_string(), "/tmp/a".to_string())]),
        },
        Request::RemoteStatus,
        Request::RemoteStartPairing,
        Request::RemoteStartLocalPairing,
        Request::RemoteCancelPairing,
        Request::RemoteRenameDevice {
            device: "0123456789abcdef".into(),
            name: "Pixel 9".into(),
        },
        Request::RemoteRevokeDevice {
            device: "0123456789abcdef".into(),
        },
        Request::UpdateStatus,
        Request::UpdateCheck,
        Request::UpdateInstall,
        Request::TelemetryStatus,
        Request::TelemetrySetEnabled { enabled: true },
        Request::TelemetryNewId,
        Request::TelemetryDeleteData,
        Request::PreviewBugReport {
            session: Some(SessionId::new("sess_1")),
            source: crate::reports::ReportSource::SlashCommand,
            category: crate::reports::BugCategory::Ui,
            title: "Clipped label".into(),
            description: "Label clips on narrow window widths.".into(),
            include_diagnostics: true,
        },
        Request::SubmitBugReport {
            session: None,
            source: crate::reports::ReportSource::Cli,
            category: crate::reports::BugCategory::General,
            title: "Crash on startup".into(),
            description: "Exits immediately when config is missing.".into(),
            include_diagnostics: false,
        },
        Request::SubmitFeedback {
            session: None,
            source: crate::reports::ReportSource::Agent,
            category: crate::reports::FeedbackCategory::Feature,
            message: "Add keyboard navigation in context view.".into(),
        },
        Request::DiskUsage,
        Request::DiskClearCache,
        Request::DiskDeleteOldLogs,
    ];
    for request in cases {
        assert!(request.validate().is_ok(), "{}", request.name());
    }
}

#[test]
fn a_request_past_a_cap_names_the_field() {
    let cases: Vec<(Request, &'static str)> = vec![
        (
            Request::SubmitBugReport {
                session: None,
                source: crate::reports::ReportSource::Cli,
                category: crate::reports::BugCategory::General,
                title: "t".repeat(crate::reports::REPORT_TITLE_MAX_CHARS + 1),
                description: "valid description here".into(),
                include_diagnostics: false,
            },
            "bug report title",
        ),
        (
            Request::SubmitFeedback {
                session: None,
                source: crate::reports::ReportSource::Cli,
                category: crate::reports::FeedbackCategory::Feature,
                message: "m".repeat(crate::reports::REPORT_BODY_MAX_CHARS + 1),
            },
            "feedback message",
        ),
        (
            Request::RemoteRenameDevice {
                device: "0123456789abcdef".into(),
                name: "n".repeat(REMOTE_DEVICE_NAME_MAX_CHARS + 1),
            },
            "remote device name",
        ),
        (
            Request::UserMessage {
                text: "x".repeat(PROMPT_MAX_BYTES + 1),
                images: Vec::new(),
                message_id: None,
                attachments: Vec::new(),
                files: Vec::new(),
            },
            "prompt text",
        ),
        (
            Request::UserMessage {
                text: "hi".into(),
                images: vec![ImageSource::Path(PathBuf::from("/tmp/p.png")); PROMPT_MAX_IMAGES + 1],
                message_id: None,
                attachments: Vec::new(),
                files: Vec::new(),
            },
            "prompt images",
        ),
        (
            Request::UserMessage {
                text: "hi".into(),
                images: Vec::new(),
                message_id: Some("m".repeat(MESSAGE_ID_MAX_CHARS + 1)),
                attachments: Vec::new(),
                files: Vec::new(),
            },
            "prompt message id",
        ),
        (
            Request::GetAgents {
                after: AgentCursor {
                    live: true,
                    id: AgentId::new("a".repeat(ID_MAX_CHARS + 1)),
                },
            },
            "agent cursor",
        ),
        (
            Request::GetHistory {
                agent: AgentId::main(),
                before_seq: None,
                limit: MAX_HISTORY_PAGE + 1,
            },
            "history page",
        ),
        (
            Request::ListSessions {
                limit: MAX_SESSION_PAGE + 1,
                cwd: None,
                before: None,
            },
            "session page",
        ),
        (
            Request::SearchSessions {
                query: "x".into(),
                limit: MAX_SESSION_SEARCH_HITS + 1,
                cwd: None,
            },
            "session search hits",
        ),
        (
            Request::BulkSessions {
                sessions: (0..=MAX_BULK_SESSIONS)
                    .map(|n| SessionId::new(format!("ses_{n}")))
                    .collect(),
                op: BulkSessionOp::Delete,
            },
            "bulk sessions",
        ),
        (
            Request::RenameSession {
                session: SessionId::new("ses_1"),
                name: Some("n".repeat(TITLE_MAX_CHARS + 1)),
            },
            "session name",
        ),
        (
            Request::CloneSession {
                session: SessionId::new("ses_1"),
                upto_item_seq: None,
                exclusive: false,
                name: Some("n".repeat(TITLE_MAX_CHARS + 1)),
            },
            "session name",
        ),
        (
            Request::CloneSession {
                session: SessionId::new("s".repeat(ID_MAX_CHARS + 1)),
                upto_item_seq: None,
                exclusive: false,
                name: None,
            },
            "cloned session",
        ),
        (
            Request::GetTaskOutput {
                task: TaskId::new("tsk_1"),
                tail_lines: MAX_TASK_TAIL_LINES + 1,
            },
            "task tail lines",
        ),
        (
            Request::ReadToolOutput {
                agent: AgentId::main(),
                call_id: CallId::new("call_1"),
                offset: 0,
                max_bytes: MAX_TOOL_OUTPUT_PAGE_BYTES + 1,
            },
            "tool output page",
        ),
        (
            Request::StatPaths {
                paths: vec!["a".into(); MAX_STAT_PATHS + 1],
            },
            "stat paths",
        ),
        (
            Request::ReadPath {
                path: "/x".repeat(PATH_MAX_BYTES),
                offset: 0,
                max_bytes: 0,
                image: true,
            },
            "read path",
        ),
        (
            Request::ReadPath {
                path: "a".into(),
                offset: 0,
                max_bytes: MAX_TOOL_OUTPUT_PAGE_BYTES + 1,
                image: false,
            },
            "read path page",
        ),
        (
            Request::PermissionReply {
                permission: PermissionId::new("perm_1"),
                decision: PermissionDecision::Deny,
                reason: Some("r".repeat(REASON_MAX_CHARS + 1)),
            },
            "permission reason",
        ),
        (
            Request::SetModel(ModelRoute::new("p", "m".repeat(NAME_MAX_CHARS + 1))),
            "model name",
        ),
        (
            Request::GetMcpPrompt {
                server: "files".into(),
                name: "read".into(),
                args: BTreeMap::from([("path".to_string(), "x".repeat(ARGS_MAX_BYTES + 1))]),
            },
            "mcp prompt args",
        ),
        (
            Request::RunPluginCommand {
                name: "p".repeat(PLUGIN_NAME_MAX_CHARS + 1),
                args: String::new(),
            },
            "plugin name",
        ),
        (
            Request::BrowseMarketplace {
                source: "s".repeat(MARKETPLACE_SOURCE_MAX_CHARS + 1),
                query: String::new(),
            },
            "marketplace source",
        ),
        (
            Request::BrowseMarketplace {
                source: "owner/repo".into(),
                query: "q".repeat(QUERY_MAX_CHARS + 1),
            },
            "marketplace query",
        ),
        (
            Request::Login {
                provider: "p".repeat(PROVIDER_MAX_CHARS + 1),
            },
            "provider",
        ),
        (
            Request::CancelLogin {
                provider: "p".repeat(PROVIDER_MAX_CHARS + 1),
            },
            "provider",
        ),
        (
            Request::RefreshRateLimits {
                provider: "p".repeat(PROVIDER_MAX_CHARS + 1),
            },
            "provider",
        ),
        (
            Request::SetApiKey {
                provider: "opencode-go".into(),
                key: "k".repeat(FREE_TEXT_MAX_CHARS + 1),
                new_account: false,
                extra: BTreeMap::new(),
            },
            "api key",
        ),
        (
            Request::RestartMcpServer {
                server: "s".repeat(SERVER_NAME_MAX_CHARS + 1),
            },
            "mcp server",
        ),
        (
            Request::AddCronJob {
                name: "n".into(),
                schedule: CronSchedule::cron("x".repeat(201)),
                prompt: "p".into(),
            },
            "cron expression",
        ),
        (
            Request::SteerAgent {
                agent: AgentId::new("agt_child"),
                text: "   ".into(),
                resume_stopped: false,
            },
            "steer text",
        ),
        (
            Request::SteerAgent {
                agent: AgentId::new("agt_child"),
                text: "x".repeat(PROMPT_MAX_BYTES + 1),
                resume_stopped: false,
            },
            "steer text",
        ),
        (
            Request::StopMonitor {
                id: MonitorId::new("m".repeat(ID_MAX_CHARS + 1)),
            },
            "monitor",
        ),
        (
            Request::Attach(Attach::Latest {
                cwd: PathBuf::from("/x".repeat(PATH_MAX_BYTES)),
            }),
            "attach cwd",
        ),
    ];
    for (request, field) in cases {
        let error = request.validate().expect_err(request.name());
        assert_eq!(error.field, field, "{}", request.name());
    }
}

#[test]
fn an_attach_key_is_capped_like_every_other_client_string() {
    let env = AttachEnvelope::new(
        1,
        Attach::New {
            cwd: PathBuf::from("/tmp"),
            model: None,
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        },
        "k".repeat(IDEMPOTENCY_KEY_MAX_CHARS + 1),
    );
    assert_eq!(
        env.validate().expect_err("overlong key").field,
        "attach idempotency key"
    );
    let env = AttachEnvelope::new(
        1,
        Attach::Latest {
            cwd: PathBuf::from("/tmp"),
        },
        "k",
    );
    assert!(env.validate().is_ok());
}

#[test]
fn a_snapshot_validates_its_collections_and_their_entries() {
    let mut over = snapshot();
    assert!(over.validate().is_ok());

    over.agents = vec![AgentInfo {
        name: "a".repeat(NAME_MAX_CHARS + 1),
        ..agent_info()
    }];
    assert_eq!(
        over.validate().expect_err("overlong agent").field,
        "agent name"
    );

    let mut over = snapshot();
    over.next_agent = Some(AgentCursor {
        live: false,
        id: AgentId::new("a".repeat(ID_MAX_CHARS + 1)),
    });
    assert_eq!(over.validate().unwrap_err().field, "agent cursor");

    let mut over = snapshot();
    over.transcript = vec![transcript_item(); SNAPSHOT_MAX_TRANSCRIPT + 1];
    assert_eq!(
        over.validate().expect_err("long transcript").field,
        "snapshot transcript"
    );

    let mut over = snapshot();
    over.cron_jobs = vec![cron_job(); crate::schedule::MAX_CRON_JOBS + 1];
    assert_eq!(
        over.validate().expect_err("too many jobs").field,
        "snapshot cron jobs"
    );
}

fn session_meta() -> SessionMeta {
    SessionMeta {
        effort: Effort::High,
        mode: Mode::Build,
        ..SessionMeta::new(
            SessionId::new("ses_1"),
            PathBuf::from("/tmp"),
            ModelRoute::new("mock", "model"),
        )
    }
}

fn agent_info() -> AgentInfo {
    AgentInfo {
        id: AgentId::new("agt_1"),
        name: "main".into(),
        kind: crate::state::AgentKind::Main,
        status: crate::state::AgentStatus::Idle,
        activity: None,
        started_at_ms: 0,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("mock", "model"),
        effort: Effort::High,
        parent: None,
        summary: None,
        error: None,
    }
}

fn transcript_item() -> TranscriptItem {
    TranscriptItem {
        agent: AgentId::main(),
        seq: 1,
        ts_ms: 0,
        kind: crate::transcript::TranscriptKind::Notice {
            level: ToastLevel::Info,
            text: String::new(),
        },
    }
}

fn cron_job() -> CronJob {
    CronJob {
        id: CronJobId::new("cron_1"),
        name: "nightly".into(),
        schedule: CronSchedule::every(60),
        prompt: "run the suite".into(),
        enabled: true,
        created_at_ms: 0,
        last_run_ms: None,
        next_run_ms: None,
        last_status: None,
    }
}

fn snapshot() -> SessionSnapshot {
    SessionSnapshot {
        meta: session_meta(),
        agents: vec![agent_info()],
        next_agent: None,
        plan: Plan::default(),
        tasks: Vec::new(),
        usage: UsageTotals::default(),
        transcript: vec![transcript_item()],
        has_more_history: false,
        pending_permissions: Vec::new(),
        pending_questions: Vec::new(),
        turn_active: false,
        active_turn: None,
        terminal_turn: None,
        terminal_error: None,
        cron_jobs: vec![cron_job()],
        monitors: Vec::new(),
        instructions: Default::default(),
        seq: 1,
    }
}

#[test]
fn transport_events_round_trip_and_global_classification() {
    let rl = Event::TransportRateLimit {
        provider: "claude-sub".into(),
        windows: vec![RateWindowInfo {
            id: "five_hour".into(),
            utilization: 0.42,
            resets_at: Some(1_760_000_000),
        }],
    };
    assert!(!rl.is_global());
    let json = serde_json::to_value(&rl).unwrap();
    assert_eq!(json["type"], "transport_rate_limit");
    assert_eq!(serde_json::from_value::<Event>(json).unwrap(), rl);

    let ev = Event::TransportEvicted {
        provider: "claude-sub".into(),
        cap: 2,
    };
    assert!(ev.is_global());
    let json = serde_json::to_value(&ev).unwrap();
    assert_eq!(json["type"], "transport_evicted");
    assert_eq!(serde_json::from_value::<Event>(json).unwrap(), ev);
}

#[test]
fn request_throughput_round_trips_as_a_session_event() {
    let ev = Event::RequestThroughput {
        agent: AgentId::main(),
        output_tokens: 420,
        stream_ms: 5_000,
    };
    assert!(!ev.is_global());
    let json = serde_json::to_value(&ev).unwrap();
    assert_eq!(json["type"], "request_throughput");
    assert_eq!(serde_json::from_value::<Event>(json).unwrap(), ev);
}

#[test]
fn clone_session_and_local_pairing_round_trip() {
    let clone = Request::CloneSession {
        session: SessionId::new("ses_src"),
        upto_item_seq: Some(9),
        exclusive: true,
        name: Some("fork".into()),
    };
    assert_eq!(clone.name(), "clone_session");
    let json = serde_json::to_value(&clone).unwrap();
    assert_eq!(json["type"], "clone_session");
    assert_eq!(json["session"], "ses_src");
    assert_eq!(json["upto_item_seq"], 9);
    assert_eq!(json["exclusive"], true);
    assert_eq!(json["name"], "fork");
    assert_eq!(serde_json::from_value::<Request>(json).unwrap(), clone);

    let minimal = serde_json::json!({"type": "clone_session", "session": "ses_src"});
    assert_eq!(
        serde_json::from_value::<Request>(minimal).unwrap(),
        Request::CloneSession {
            session: SessionId::new("ses_src"),
            upto_item_seq: None,
            exclusive: false,
            name: None,
        }
    );

    let reply = Reply::SessionCloned {
        meta: session_meta(),
    };
    let json = serde_json::to_value(&reply).unwrap();
    assert_eq!(json["type"], "session_cloned");
    assert_eq!(serde_json::from_value::<Reply>(json).unwrap(), reply);

    let local_pair = Request::RemoteStartLocalPairing;
    assert_eq!(local_pair.name(), "remote_start_local_pairing");
    let json = serde_json::to_value(&local_pair).unwrap();
    assert_eq!(
        json,
        serde_json::json!({"type": "remote_start_local_pairing"})
    );
    assert_eq!(serde_json::from_value::<Request>(json).unwrap(), local_pair);
}
