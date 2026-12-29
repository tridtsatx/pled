//! Headless prompt state and daemon interaction tests.

use super::driver::run_headless_with_timeout;
use super::*;
use pled_harness_ipc::{self as ipc, Endpoint, Listener, WriteHalf};
use pled_harness_types::ids::{AgentId, TurnId};
use pled_harness_types::model::{Effort, ModelRoute};
use pled_harness_types::state::{AgentKind, AgentStatus, Mode, Plan, SessionMeta, UsageTotals};
use pled_harness_types::{Envelope, PROTOCOL_VERSION, ServerMessage, SessionStatusKind};
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

fn assistant_item(seq: u64, text: &str, complete: bool) -> TranscriptItem {
    TranscriptItem {
        seq,
        agent: AgentId::main(),
        ts_ms: 1,
        kind: TranscriptKind::Assistant {
            text: text.to_string(),
            complete,
        },
    }
}

fn main_agent(status: AgentStatus, error: Option<&str>) -> AgentInfo {
    AgentInfo {
        id: AgentId::main(),
        name: "main".to_string(),
        kind: AgentKind::Main,
        status,
        activity: None,
        started_at_ms: 1,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("provider", "model"),
        effort: Effort::Low,
        parent: None,
        summary: None,
        error: error.map(str::to_string),
    }
}

fn sub_agent(id: &str, status: AgentStatus) -> AgentInfo {
    AgentInfo {
        id: AgentId::new(id),
        name: id.to_string(),
        kind: AgentKind::Sub,
        status,
        activity: None,
        started_at_ms: 1,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("provider", "model"),
        effort: Effort::Low,
        parent: Some(AgentId::main()),
        summary: None,
        error: None,
    }
}

fn snapshot(seq: u64, transcript: Vec<TranscriptItem>) -> SessionSnapshot {
    SessionSnapshot {
        meta: SessionMeta {
            created_at_ms: 1,
            updated_at_ms: 1,
            effort: Effort::Low,
            mode: Mode::Build,
            ..SessionMeta::new(
                SessionId::new("ses_headless"),
                PathBuf::from("/tmp"),
                ModelRoute::new("provider", "model"),
            )
        },
        agents: Vec::new(),
        next_agent: None,
        plan: Plan::default(),
        tasks: Vec::new(),
        usage: UsageTotals::default(),
        transcript,
        has_more_history: false,
        pending_permissions: Vec::new(),
        pending_questions: Vec::new(),
        turn_active: true,
        active_turn: None,
        terminal_turn: None,
        terminal_error: None,
        cron_jobs: Vec::new(),
        monitors: Vec::new(),
        instructions: Default::default(),
        seq,
    }
}

fn permission(id: &str) -> PermissionRequest {
    PermissionRequest {
        id: PermissionId::new(id),
        agent: AgentId::main(),
        agent_name: "main".to_string(),
        call_id: CallId::new("call_1"),
        tool: "bash".to_string(),
        title: "Bash: cargo test".to_string(),
        detail: String::new(),
        risk: None,
        created_at_ms: 1,
        project_rule: None,
    }
}

fn admitted_turn(message_id: &str) -> TurnId {
    TurnId::new(format!("trn_{message_id}"))
}

async fn send_server_message(write_half: &mut WriteHalf, message: ServerMessage) {
    let mut encoded = serde_json::to_string(&message).unwrap();
    encoded.push('\n');
    write_half.write_all(encoded.as_bytes()).await.unwrap();
    write_half.flush().await.unwrap();
}

async fn run_permission_headless_daemon(
    listener: Listener,
    permissions: mpsc::UnboundedSender<(PermissionId, PermissionDecision)>,
) {
    let stream = listener.accept().await.unwrap();
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).await.unwrap() == 0 {
            return;
        }
        let Envelope { id, req } = serde_json::from_str(line.trim()).unwrap();
        match req {
            Request::Hello(_) => {
                send_server_message(
                    &mut write_half,
                    ServerMessage::Reply {
                        id,
                        reply: Reply::Hello {
                            daemon_version: "t".to_string(),
                            protocol: PROTOCOL_VERSION,
                            pid: 1,
                            host_name: None,
                        },
                    },
                )
                .await;
            }
            Request::Attach(_) => {
                let mut attached = snapshot(0, Vec::new());
                attached.pending_permissions = vec![permission("perm_snapshot")];
                send_server_message(
                    &mut write_half,
                    ServerMessage::Reply {
                        id,
                        reply: Reply::Attached(attached),
                    },
                )
                .await;
            }
            Request::PermissionReply {
                permission,
                decision,
                ..
            } => {
                permissions.send((permission.clone(), decision)).unwrap();
                send_server_message(
                    &mut write_half,
                    ServerMessage::Reply {
                        id,
                        reply: Reply::Ok,
                    },
                )
                .await;
                send_server_message(
                    &mut write_half,
                    ServerMessage::Event {
                        seq: 1,
                        event: Event::PermissionResolved {
                            permission,
                            decision,
                            reason: Some("auto-denied".to_string()),
                        },
                    },
                )
                .await;
            }
            Request::UserMessage { message_id, .. } => {
                let turn = admitted_turn(message_id.as_deref().unwrap());
                send_server_message(
                    &mut write_half,
                    ServerMessage::Reply {
                        id,
                        reply: Reply::Ok,
                    },
                )
                .await;
                send_server_message(
                    &mut write_half,
                    ServerMessage::Event {
                        seq: 2,
                        event: Event::TurnStarted {
                            agent: AgentId::main(),
                            turn: turn.clone(),
                        },
                    },
                )
                .await;
                send_server_message(
                    &mut write_half,
                    ServerMessage::Event {
                        seq: 3,
                        event: Event::TurnEnded {
                            agent: AgentId::main(),
                            turn,
                            usage: None,
                            stop: TurnStop::Completed,
                        },
                    },
                )
                .await;
                return;
            }
            _ => {
                send_server_message(
                    &mut write_half,
                    ServerMessage::Reply {
                        id,
                        reply: Reply::Ok,
                    },
                )
                .await;
            }
        }
    }
}

async fn run_reconnect_headless_daemon(
    listener: Listener,
    message_ids: mpsc::UnboundedSender<Option<String>>,
) {
    let mut connection = 0;
    loop {
        let stream = listener.accept().await.unwrap();
        let (read_half, mut write_half) = stream.into_split();
        let mut reader = BufReader::new(read_half);
        let mut line = String::new();
        loop {
            line.clear();
            if reader.read_line(&mut line).await.unwrap() == 0 {
                break;
            }
            let Envelope { id, req } = serde_json::from_str(line.trim()).unwrap();
            match req {
                Request::Hello(_) => {
                    send_server_message(
                        &mut write_half,
                        ServerMessage::Reply {
                            id,
                            reply: Reply::Hello {
                                daemon_version: "t".to_string(),
                                protocol: PROTOCOL_VERSION,
                                pid: 1,
                                host_name: None,
                            },
                        },
                    )
                    .await;
                }
                Request::Attach(_) => {
                    send_server_message(
                        &mut write_half,
                        ServerMessage::Reply {
                            id,
                            reply: Reply::Attached(snapshot(0, Vec::new())),
                        },
                    )
                    .await;
                }
                Request::UserMessage { message_id, .. } => {
                    message_ids.send(message_id.clone()).unwrap();
                    if connection == 0 {
                        break;
                    }
                    let turn = admitted_turn(message_id.as_deref().unwrap());
                    send_server_message(
                        &mut write_half,
                        ServerMessage::Reply {
                            id,
                            reply: Reply::Ok,
                        },
                    )
                    .await;
                    send_server_message(
                        &mut write_half,
                        ServerMessage::Event {
                            seq: 1,
                            event: Event::TurnStarted {
                                agent: AgentId::main(),
                                turn: turn.clone(),
                            },
                        },
                    )
                    .await;
                    send_server_message(
                        &mut write_half,
                        ServerMessage::Event {
                            seq: 2,
                            event: Event::TurnEnded {
                                agent: AgentId::main(),
                                turn,
                                usage: None,
                                stop: TurnStop::Completed,
                            },
                        },
                    )
                    .await;
                    return;
                }
                _ => {
                    send_server_message(
                        &mut write_half,
                        ServerMessage::Reply {
                            id,
                            reply: Reply::Ok,
                        },
                    )
                    .await;
                }
            }
        }
        connection += 1;
    }
}

async fn run_error_headless_daemon(listener: Listener, interrupted: mpsc::UnboundedSender<bool>) {
    let stream = listener.accept().await.unwrap();
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).await.unwrap() == 0 {
            return;
        }
        let Envelope { id, req } = serde_json::from_str(line.trim()).unwrap();
        match req {
            Request::Hello(_) => {
                send_server_message(
                    &mut write_half,
                    ServerMessage::Reply {
                        id,
                        reply: Reply::Hello {
                            daemon_version: "t".to_string(),
                            protocol: PROTOCOL_VERSION,
                            pid: 1,
                            host_name: None,
                        },
                    },
                )
                .await;
            }
            Request::Attach(_) => {
                send_server_message(
                    &mut write_half,
                    ServerMessage::Reply {
                        id,
                        reply: Reply::Attached(snapshot(0, Vec::new())),
                    },
                )
                .await;
            }
            Request::UserMessage { .. } => {
                send_server_message(
                    &mut write_half,
                    ServerMessage::Reply {
                        id,
                        reply: Reply::Error {
                            message: "rejected".to_string(),
                        },
                    },
                )
                .await;
            }
            Request::InterruptAll => {
                interrupted.send(true).unwrap();
                send_server_message(
                    &mut write_half,
                    ServerMessage::Reply {
                        id,
                        reply: Reply::Ok,
                    },
                )
                .await;
                return;
            }
            _ => {
                send_server_message(
                    &mut write_half,
                    ServerMessage::Reply {
                        id,
                        reply: Reply::Ok,
                    },
                )
                .await;
            }
        }
    }
}

async fn run_timeout_headless_daemon(listener: Listener, interrupted: mpsc::UnboundedSender<bool>) {
    let stream = listener.accept().await.unwrap();
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).await.unwrap() == 0 {
            return;
        }
        let Envelope { id, req } = serde_json::from_str(line.trim()).unwrap();
        match req {
            Request::Hello(_) => {
                send_server_message(
                    &mut write_half,
                    ServerMessage::Reply {
                        id,
                        reply: Reply::Hello {
                            daemon_version: "t".to_string(),
                            protocol: PROTOCOL_VERSION,
                            pid: 1,
                            host_name: None,
                        },
                    },
                )
                .await;
            }
            Request::Attach(_) => {
                send_server_message(
                    &mut write_half,
                    ServerMessage::Reply {
                        id,
                        reply: Reply::Attached(snapshot(0, Vec::new())),
                    },
                )
                .await;
            }
            Request::UserMessage { .. } => {}
            Request::InterruptAll => {
                interrupted.send(true).unwrap();
                send_server_message(
                    &mut write_half,
                    ServerMessage::Reply {
                        id,
                        reply: Reply::Ok,
                    },
                )
                .await;
                return;
            }
            _ => {
                send_server_message(
                    &mut write_half,
                    ServerMessage::Reply {
                        id,
                        reply: Reply::Ok,
                    },
                )
                .await;
            }
        }
    }
}

fn context(connection_epoch: u64) -> ClientEventContext {
    ClientEventContext {
        connection_epoch,
        session_epoch: 1,
        session: Some(SessionId::new("ses_headless")),
    }
}

fn run_state(snapshot: &SessionSnapshot, connection_epoch: u64) -> RunState {
    RunState::new(
        snapshot,
        context(connection_epoch),
        TurnId::new("trn_headless"),
    )
}

#[test]
fn dropped_middle_delta_prints_authoritative_replacement_once() {
    let mut state = run_state(&snapshot(1, Vec::new()), 1);
    assert_eq!(
        state.apply_event(&Event::TextDelta {
            agent: AgentId::main(),
            item_seq: 3,
            text: "hello ".into(),
        }),
        ["hello "]
    );
    assert_eq!(
        state.apply_event(&Event::TextDelta {
            agent: AgentId::main(),
            item_seq: 3,
            text: "world".into(),
        }),
        ["world"]
    );
    assert_eq!(
        state.apply_event(&Event::ItemUpdated(assistant_item(
            3,
            "hello brave world",
            true,
        ))),
        ["brave world"]
    );
    assert!(
        state
            .apply_event(&Event::ItemUpdated(assistant_item(
                3,
                "hello brave world",
                true,
            )))
            .is_empty()
    );
}

#[test]
fn headless_resync_marker_replays_final_without_double_output() {
    let mut state = run_state(&snapshot(1, Vec::new()), 1);
    state.apply_event(&Event::TextDelta {
        agent: AgentId::main(),
        item_seq: 4,
        text: "partial".into(),
    });
    let recovered = snapshot(
        5,
        vec![assistant_item(4, "partial authoritative text", true)],
    );
    assert_eq!(state.replay_snapshot(&recovered), [" authoritative text"]);
    assert!(state.replay_snapshot(&recovered).is_empty());
}

#[test]
fn resync_replays_a_partial_authoritative_item_without_duplicate_prefix() {
    let initial = snapshot(1, vec![assistant_item(4, "partial", false)]);
    let mut state = run_state(&initial, 1);
    assert!(state.replay_snapshot(&initial).is_empty());
    let recovered = snapshot(2, vec![assistant_item(4, "partial final", true)]);
    assert_eq!(state.replay_snapshot(&recovered), [" final"]);
    assert!(state.replay_snapshot(&recovered).is_empty());
}

#[test]
fn json_snapshot_and_recovery_lines_have_stable_envelopes() {
    let snapshot = snapshot(3, Vec::new());
    let value: serde_json::Value =
        serde_json::from_str(&snapshot_json_line(None, &snapshot).unwrap()).unwrap();
    assert_eq!(value["type"], "snapshot");
    assert!(value["snapshot"].is_object());
    let value: serde_json::Value =
        serde_json::from_str(&snapshot_json_line(Some("resync"), &snapshot).unwrap()).unwrap();
    assert_eq!(value["type"], "recovery");
    assert_eq!(value["reason"], "resync");
    assert!(value["snapshot"].is_object());
}

#[test]
fn json_event_line_drops_stale_context_and_duplicate_sequence() {
    let mut state = run_state(&snapshot(0, Vec::new()), 1);
    let event = Event::TextDelta {
        agent: AgentId::main(),
        item_seq: 2,
        text: "answer".into(),
    };
    assert!(
        json_event_line(&mut state, &context(0), &context(1), 2, &event,)
            .unwrap()
            .is_none()
    );
    assert!(state.event_floor == 0);
    assert!(
        json_event_line(&mut state, &context(1), &context(1), 2, &event)
            .unwrap()
            .is_some()
    );
    assert!(
        json_event_line(&mut state, &context(1), &context(1), 2, &event)
            .unwrap()
            .is_none()
    );
    let line = json_event_line(&mut state, &context(1), &context(1), 3, &event)
        .unwrap()
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["seq"], 3);
    assert!(value.get("type").is_none());
    let global = Event::SessionStatus {
        session: SessionId::new("ses_headless"),
        status: SessionStatusKind::Working,
    };
    assert!(
        json_event_line(&mut state, &context(1), &context(1), 4, &global)
            .unwrap()
            .is_some()
    );
    assert!(
        json_event_line(&mut state, &context(1), &context(1), 4, &global)
            .unwrap()
            .is_none()
    );
}

#[test]
fn idle_snapshot_completes_after_submitted_prompt() {
    let mut state = run_state(&snapshot(1, Vec::new()), 1);
    state.mark_prompt_submitted();
    let mut foreign = snapshot(2, Vec::new());
    foreign.turn_active = false;
    foreign.terminal_turn = Some(TurnId::new("trn_foreign"));
    foreign.terminal_error = Some("foreign failure".to_string());
    foreign.agents = vec![main_agent(AgentStatus::Idle, None)];
    assert!(state.snapshot_stop(&foreign).is_none());
    let mut idle = snapshot(2, Vec::new());
    idle.turn_active = false;
    idle.terminal_turn = Some(TurnId::new("trn_headless"));
    idle.agents = vec![main_agent(AgentStatus::Idle, None)];
    assert_eq!(state.snapshot_stop(&idle), Some(TurnStop::Completed));
    idle.agents[0].status = AgentStatus::Failed;
    idle.agents[0].error = Some("provider exploded".to_string());
    assert!(matches!(
        state.snapshot_stop(&idle),
        Some(TurnStop::Failed { message }) if message == "provider exploded"
    ));
    let mut failed_notice = snapshot(3, Vec::new());
    failed_notice.turn_active = false;
    failed_notice.terminal_turn = Some(TurnId::new("trn_headless"));
    failed_notice.agents = vec![main_agent(AgentStatus::Idle, None)];
    failed_notice.transcript = vec![TranscriptItem {
        seq: 1,
        agent: AgentId::main(),
        ts_ms: 1,
        kind: TranscriptKind::Notice {
            level: ToastLevel::Error,
            text: "turn failed: snapshot failure".to_string(),
        },
    }];
    assert!(matches!(
        state.snapshot_stop(&failed_notice),
        Some(TurnStop::Failed { message }) if message == "snapshot failure"
    ));
}

#[test]
fn context_overflow_in_headless_mode_has_actionable_advice() {
    let stop = TurnStop::Failed {
        message: "request failed: context length exceeded: max 32k".into(),
    };
    let error = finish_turn(stop, true).unwrap_err().to_string();
    assert!(error.contains("max 32k"));
    assert!(error.contains("larger context"));
}

#[test]
fn turn_completion_uses_matching_terminal_fence() {
    let mut state = run_state(&snapshot(1, Vec::new()), 1);
    let current = TurnId::new("trn_headless");
    let stale = TurnId::new("trn_stale");
    state.mark_prompt_submitted();

    assert!(!state.observe_turn_started(&AgentId::main(), &stale));
    assert!(!state.observe_turn_ended(&AgentId::main(), &stale, &TurnStop::Completed,));
    assert!(state.current_stop().is_none());
    assert!(state.observe_turn_started(&AgentId::main(), &current));
    assert!(!state.observe_turn_ended(&AgentId::main(), &stale, &TurnStop::Completed,));
    assert!(state.current_stop().is_none());
    assert!(state.observe_turn_ended(&AgentId::main(), &current, &TurnStop::Completed,));
    assert_eq!(state.current_stop(), Some(TurnStop::Completed));
}

#[test]
fn completed_turn_waits_for_permission_resolution() {
    let mut state = run_state(&snapshot(1, Vec::new()), 1);
    let turn = TurnId::new("trn_headless");
    let request = permission("perm_lifecycle");
    state.mark_prompt_submitted();
    assert!(state.observe_permission(&request));
    let (id, _) = state.next_permission().unwrap();
    state.mark_permission_replied(&id);
    assert!(state.next_permission().is_none());
    assert!(state.observe_turn_started(&AgentId::main(), &turn));
    assert!(state.observe_turn_ended(&AgentId::main(), &turn, &TurnStop::Completed,));
    assert!(state.current_stop().is_none());

    state.finish_permission(&id);
    assert_eq!(state.current_stop(), Some(TurnStop::Completed));
}

#[test]
fn subagent_completion_requires_the_followup_main_turn() {
    let mut state = run_state(&snapshot(1, Vec::new()), 1);
    let main_turn = TurnId::new("trn_headless");
    let subagent = AgentId::new("agt_sub");
    let subagent_turn = TurnId::new("trn_sub");
    let followup = TurnId::new("trn_followup");
    state.mark_prompt_submitted();
    state.observe_agent(&sub_agent("agt_sub", AgentStatus::RunningTool));
    assert!(state.observe_turn_started(&AgentId::main(), &main_turn));
    assert!(state.observe_turn_ended(&AgentId::main(), &main_turn, &TurnStop::Completed,));
    assert!(state.current_stop().is_none());
    assert!(state.observe_turn_started(&subagent, &subagent_turn));
    state.observe_agent(&sub_agent("agt_sub", AgentStatus::Finished));
    assert!(state.current_stop().is_none());
    assert!(state.observe_turn_ended(&subagent, &subagent_turn, &TurnStop::Completed,));
    assert!(state.current_stop().is_none());
    assert!(state.observe_turn_started(&AgentId::main(), &followup));
    assert!(state.observe_turn_ended(&AgentId::main(), &followup, &TurnStop::Completed,));
    assert_eq!(state.current_stop(), Some(TurnStop::Completed));
}

#[test]
fn retained_transcript_and_tool_state_are_bounded() {
    let mut state = run_state(&snapshot(1, Vec::new()), 1);
    let extra = 32;
    for seq in 1..=MAX_RETAINED_TRANSCRIPT_ITEMS + extra {
        state.apply_event(&Event::ItemUpdated(assistant_item(
            seq as u64,
            &format!("item-{seq}"),
            true,
        )));
    }
    assert_eq!(state.items.len(), MAX_RETAINED_TRANSCRIPT_ITEMS);
    assert_eq!(state.item_floor, Some(extra as u64));
    assert!(
        state
            .apply_event(&Event::ItemUpdated(assistant_item(1, "evicted", true)))
            .is_empty()
    );

    for index in 0..MAX_RETAINED_TOOL_STATUSES + extra {
        let call_id = CallId::new(format!("call_{index}"));
        let item = TranscriptItem {
            seq: index as u64 + 1,
            agent: AgentId::main(),
            ts_ms: 1,
            kind: TranscriptKind::ToolCall {
                call_id: call_id.clone(),
                name: "bash".to_string(),
                title: "bash".to_string(),
                intent: None,
                status: ToolStatus::Running,
                preview: String::new(),
                diff: None,
                duration_ms: None,
                task: None,
            },
        };
        assert!(state.observe_tool(&item).is_some());
    }
    assert_eq!(state.tool_statuses.len(), MAX_RETAINED_TOOL_STATUSES);
    assert_eq!(state.tool_status_order.len(), MAX_RETAINED_TOOL_STATUSES);
}

#[test]
fn initial_snapshot_permissions_are_queued_for_denial() {
    let request = permission("perm_snapshot");
    let mut initial = snapshot(1, Vec::new());
    initial.pending_permissions = vec![request.clone()];
    let state = run_state(&initial, 1);
    assert_eq!(state.next_permission().unwrap().0, request.id);
}

#[test]
fn permission_ids_are_deduplicated_until_resolution() {
    let mut state = run_state(&snapshot(1, Vec::new()), 1);
    let request = permission("perm_1");
    assert!(state.observe_permission(&request));
    assert!(!state.observe_permission(&request));
    let (id, pending) = state.next_permission().unwrap();
    assert_eq!(id, request.id);
    assert_eq!(pending.id, request.id);
    state.finish_permission(&id);
    assert!(!state.observe_permission(&request));
    assert!(state.next_permission().is_none());
}

#[tokio::test]
async fn run_headless_denies_snapshot_permissions_once() {
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("run-permission.sock");
    let listener = ipc::bind(&Endpoint::new(&socket)).unwrap();
    let (permission_tx, mut permission_rx) = mpsc::unbounded_channel();
    let server = tokio::spawn(run_permission_headless_daemon(listener, permission_tx));

    let result = tokio::time::timeout(
        Duration::from_secs(5),
        run_headless(RunOptions {
            prompt: "use a tool".to_string(),
            json: false,
            attach: Attach::New {
                cwd: PathBuf::from("/tmp"),
                model: None,
                effort: None,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            },
            overrides: Vec::new(),
            socket: Some(socket),
            paths: Paths::under(directory.path()),
        }),
    )
    .await
    .unwrap();
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        permission_rx.recv().await.unwrap(),
        (PermissionId::new("perm_snapshot"), PermissionDecision::Deny)
    );
    assert!(permission_rx.try_recv().is_err());
    server.await.unwrap();
}

#[tokio::test]
async fn run_headless_reconnects_and_retries_submitted_message_id() {
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("run-reconnect.sock");
    let listener = ipc::bind(&Endpoint::new(&socket)).unwrap();
    let (message_ids_tx, mut message_ids_rx) = mpsc::unbounded_channel();
    let server = tokio::spawn(run_reconnect_headless_daemon(listener, message_ids_tx));

    let result = tokio::time::timeout(
        Duration::from_secs(8),
        run_headless(RunOptions {
            prompt: "finish this".to_string(),
            json: true,
            attach: Attach::New {
                cwd: PathBuf::from("/tmp"),
                model: None,
                effort: None,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            },
            overrides: Vec::new(),
            socket: Some(socket),
            paths: Paths::under(directory.path()),
        }),
    )
    .await
    .unwrap();
    assert!(result.is_ok(), "{result:?}");
    let first = message_ids_rx.recv().await.unwrap();
    let second = message_ids_rx.recv().await.unwrap();
    assert_eq!(first, second);
    server.await.unwrap();
}

#[tokio::test]
async fn run_headless_interrupts_all_after_errors() {
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("run-error.sock");
    let listener = ipc::bind(&Endpoint::new(&socket)).unwrap();
    let (interrupted_tx, mut interrupted_rx) = mpsc::unbounded_channel();
    let server = tokio::spawn(run_error_headless_daemon(listener, interrupted_tx));

    let result = tokio::time::timeout(
        Duration::from_secs(5),
        run_headless(RunOptions {
            prompt: "fail".to_string(),
            json: false,
            attach: Attach::New {
                cwd: PathBuf::from("/tmp"),
                model: None,
                effort: None,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            },
            overrides: Vec::new(),
            socket: Some(socket),
            paths: Paths::under(directory.path()),
        }),
    )
    .await
    .unwrap();
    assert!(result.is_err());
    assert!(interrupted_rx.recv().await.is_some());
    server.await.unwrap();
}

#[tokio::test]
async fn run_headless_interrupts_all_after_timeout() {
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("run-timeout.sock");
    let listener = ipc::bind(&Endpoint::new(&socket)).unwrap();
    let (interrupted_tx, mut interrupted_rx) = mpsc::unbounded_channel();
    let server = tokio::spawn(run_timeout_headless_daemon(listener, interrupted_tx));

    let result = tokio::time::timeout(
        Duration::from_secs(6),
        run_headless_with_timeout(
            RunOptions {
                prompt: "hang".to_string(),
                json: false,
                attach: Attach::New {
                    cwd: PathBuf::from("/tmp"),
                    model: None,
                    effort: None,
                    mode: None,
                    profile: None,
                    max_turns: None,
                    max_budget_usd: None,
                },
                overrides: Vec::new(),
                socket: Some(socket),
                paths: Paths::under(directory.path()),
            },
            Duration::from_millis(100),
        ),
    )
    .await
    .unwrap();
    assert!(result.is_err());
    assert!(interrupted_rx.recv().await.is_some());
    server.await.unwrap();
}

#[tokio::test]
async fn resync_marker_requests_snapshot_with_current_context() {
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("run-resync.sock");
    let listener = ipc::bind(&Endpoint::new(&socket)).unwrap();
    let (snapshot_request_tx, mut snapshot_request_rx) = mpsc::unbounded_channel();
    let server = tokio::spawn(async move {
        let stream = listener.accept().await.unwrap();
        let (read_half, mut write_half) = stream.into_split();
        let mut reader = BufReader::new(read_half);
        let mut line = String::new();
        loop {
            line.clear();
            if reader.read_line(&mut line).await.unwrap() == 0 {
                break;
            }
            let Envelope { id, req } = serde_json::from_str(line.trim()).unwrap();
            let messages = match req {
                Request::Hello(_) => vec![ServerMessage::Reply {
                    id,
                    reply: Reply::Hello {
                        daemon_version: "t".to_string(),
                        protocol: PROTOCOL_VERSION,
                        pid: 1,
                        host_name: None,
                    },
                }],
                Request::Attach(_) => vec![
                    ServerMessage::Reply {
                        id,
                        reply: Reply::Attached(snapshot(0, Vec::new())),
                    },
                    ServerMessage::Resync { current_seq: None },
                ],
                Request::GetSnapshot => {
                    snapshot_request_tx.send(()).unwrap();
                    vec![ServerMessage::Reply {
                        id,
                        reply: Reply::Snapshot(snapshot(
                            5,
                            vec![assistant_item(4, "partial authoritative text", true)],
                        )),
                    }]
                }
                _ => vec![ServerMessage::Reply {
                    id,
                    reply: Reply::Ok,
                }],
            };
            for message in messages {
                let mut encoded = serde_json::to_string(&message).unwrap();
                encoded.push('\n');
                write_half.write_all(encoded.as_bytes()).await.unwrap();
                write_half.flush().await.unwrap();
            }
        }
    });

    let mut options = ClientOptions::new(Paths::under(directory.path()), "t");
    options.socket = Some(socket);
    options.spawn_daemon = false;
    let (client, mut events) = Client::connect(options).await.unwrap();
    assert!(matches!(
        events.recv().await,
        Some(ClientEvent::Connected { .. })
    ));
    let attached = client
        .attach(Attach::New {
            cwd: PathBuf::from("/tmp"),
            model: None,
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .unwrap();
    let marker = events.recv().await.unwrap();
    let ClientEvent::ResyncNeeded { context } = marker else {
        panic!("expected resync marker")
    };
    let mut state = RunState::new(&attached, context.clone(), TurnId::new("trn_headless"));
    state.apply_event(&Event::TextDelta {
        agent: AgentId::main(),
        item_seq: 4,
        text: "partial".into(),
    });

    assert_eq!(
        recover_resync(&client, context, &mut state).await,
        [" authoritative text"]
    );
    assert!(snapshot_request_rx.try_recv().is_ok());
    assert!(
        state
            .apply_event(&Event::ItemUpdated(assistant_item(
                4,
                "partial authoritative text",
                true,
            )))
            .is_empty()
    );

    client.close().await;
    server.await.unwrap();
}

async fn recover_resync(
    client: &Client,
    context: ClientEventContext,
    state: &mut RunState,
) -> Vec<String> {
    match fetch_recovery_snapshot(client, context.clone(), state).await {
        Ok(Some(snapshot)) if state.accept_snapshot(&context, &snapshot, client) => {
            state.replay_snapshot(&snapshot)
        }
        Ok(_) => Vec::new(),
        Err(ClientError::Disconnected | ClientError::StaleSession) => Vec::new(),
        Err(error) => {
            eprintln!("snapshot recovery error: {error}");
            Vec::new()
        }
    }
}
