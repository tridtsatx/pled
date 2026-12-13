mod common;

use std::time::Instant;

use common::*;
use pled_harness_client::{ClientEvent, ClientEventContext};
use pled_harness_tui::layout::ScreenLayout;
use pled_harness_tui::state::{AppState, CellKind, Focus, PanelTarget, PromptBatch};
use pled_harness_types::ids::{AgentId, SessionId};
use pled_harness_types::model::{Effort, ModelRoute};
use pled_harness_types::state::{AgentStatus, ProgressSource, TaskProgress, TaskStatus};
use pled_harness_types::transcript::{DiffStat, ToolStatus};
use pled_harness_types::{Attach, Config, Request, TranscriptItem, TranscriptKind};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

#[test]
fn session_cost_marks_unpriced_requests_in_the_rail_and_footer() {
    for (width, cost, unpriced, label) in [
        (120, Some(1.84), 2, "? + $1.84"),
        (80, Some(1.84), 2, "? + $1.84"),
        (120, None, 2, "unpriced"),
        (120, Some(1.84), 0, "$1.84"),
    ] {
        let mut snapshot = make_base_snapshot();
        snapshot.usage.cost_usd = cost;
        snapshot.usage.unpriced_requests = unpriced;
        snapshot.usage.warm_pings = 3;
        let mut state = create_state(width, 34, snapshot);
        let mut terminal = Terminal::new(TestBackend::new(width, 34)).unwrap();
        let mut layout = ScreenLayout::default();
        terminal
            .draw(|frame| layout = prepare_and_draw_frame(frame, &mut state))
            .unwrap();

        let view = terminal.backend().to_string();
        assert!(
            view.contains(&format!("cost    {label} · 3 warm")),
            "{view}"
        );
        if width == 120 {
            let buffer = terminal.backend().buffer();
            let footer: String = (0..layout.rail_separator.x)
                .map(|x| buffer.cell((x, layout.footer.y)).unwrap().symbol())
                .collect();
            assert!(footer.contains(label), "{footer}");
        }
        if cost.is_none() {
            assert!(!view.contains('$'), "{view}");
        }
    }
}

#[test]
fn test_mockup_state_01_120x34() {
    let snapshot = make_base_snapshot();
    let mut state = create_state(120, 34, snapshot);

    let backend = TestBackend::new(120, 34);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut layout = ScreenLayout::default();
    terminal
        .draw(|f| {
            layout = prepare_and_draw_frame(f, &mut state);
        })
        .unwrap();

    // Assert that column rail_separator.x is │ on EVERY row
    assert!(layout.rail_separator.width > 0);
    let sep_x = layout.rail_separator.x;
    for y in 0..34 {
        let cell = terminal.backend().buffer().cell((sep_x, y)).unwrap();
        assert_eq!(
            cell.symbol(),
            "│",
            "Row {y} must have vertical separator '│' at column {sep_x}, but found '{}'",
            cell.symbol()
        );
    }

    let view = format!("{}", terminal.backend());
    insta::assert_snapshot!("state_01_120x34", view);
}

#[test]
fn test_mockup_state_01_100x30() {
    let snapshot = make_base_snapshot();
    let mut state = create_state(100, 30, snapshot);

    let backend = TestBackend::new(100, 30);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut layout = ScreenLayout::default();
    terminal
        .draw(|f| {
            layout = prepare_and_draw_frame(f, &mut state);
        })
        .unwrap();

    // Assert that column rail_separator.x is │ on EVERY row
    assert!(layout.rail_separator.width > 0);
    let sep_x = layout.rail_separator.x;
    for y in 0..30 {
        let cell = terminal.backend().buffer().cell((sep_x, y)).unwrap();
        assert_eq!(
            cell.symbol(),
            "│",
            "Row {y} must have vertical separator '│' at column {sep_x}, but found '{}'",
            cell.symbol()
        );
    }

    let view = format!("{}", terminal.backend());
    insta::assert_snapshot!("state_01_100x30", view);
}

#[test]
fn test_mockup_state_01_80x24() {
    let snapshot = make_base_snapshot();
    let mut state = create_state(80, 24, snapshot);

    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal
        .draw(|f| {
            prepare_and_draw_frame(f, &mut state);
        })
        .unwrap();

    let view = format!("{}", terminal.backend());
    insta::assert_snapshot!("state_01_80x24", view);
}

#[test]
fn test_mockup_state_01_60x20() {
    let snapshot = make_base_snapshot();
    let mut state = create_state(60, 20, snapshot);

    let backend = TestBackend::new(60, 20);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal
        .draw(|f| {
            prepare_and_draw_frame(f, &mut state);
        })
        .unwrap();

    let view = format!("{}", terminal.backend());
    insta::assert_snapshot!("state_01_60x20", view);
}

#[test]
fn test_mockup_state_02_select_agent() {
    let snapshot = make_base_snapshot();
    let mut state = create_state(120, 34, snapshot);
    state.focus = Focus::SelectAgent { index: 3 };
    settle_focus(&mut state);

    let backend = TestBackend::new(120, 34);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal
        .draw(|f| {
            prepare_and_draw_frame(f, &mut state);
        })
        .unwrap();

    let view = format!("{}", terminal.backend());
    insta::assert_snapshot!("state_02_120x34", view);
}

#[test]
fn test_mockup_state_03_panel() {
    let snapshot = make_base_snapshot();
    let mut state = create_state(120, 34, snapshot);
    // This mockup is the split view; the replace view has its own snapshot below.
    state.config.ui.agent_view = pled_harness_types::config::AgentView::Panel;

    let target = PanelTarget::Agent(AgentId::new("agt_3"));
    state.focus = Focus::Panel {
        target: target.clone(),
        follow: false,
        follow_paused: false,
    };
    state.panel.target = Some(target);
    settle_focus(&mut state);

    let panel_items = vec![
        TranscriptItem {
            seq: 101,
            agent: AgentId::new("agt_3"),
            ts_ms: 1310,
            kind: TranscriptKind::User {
                text: "Update rail.rs with new layout".into(),
            },
        },
        TranscriptItem {
            seq: 102,
            agent: AgentId::new("agt_3"),
            ts_ms: 1320,
            kind: TranscriptKind::Assistant {
                text: "Here is the diff for rail rendering.".into(),
                complete: true,
            },
        },
        TranscriptItem {
            seq: 103,
            agent: AgentId::new("agt_3"),
            ts_ms: 1330,
            kind: TranscriptKind::ToolCall {
                call_id: "call_diff".into(),
                name: "edit_file".into(),
                title: "crates/pled-harness-tui/src/ui/rail.rs".into(),
                intent: None,
                status: ToolStatus::Ok,
                preview: "--- a/rail.rs\n+++ b/rail.rs\n@@ -10,3 +10,5 @@\n+use ratatui::Frame;\n-old_code();\n+new_code();\n".into(),
                diff: Some(DiffStat { added: 64, removed: 12 }),
                duration_ms: Some(85),
                task: None,
            },
        },
    ];
    state.panel.agent_transcript.reset(panel_items, false);

    let backend = TestBackend::new(120, 34);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal
        .draw(|f| {
            prepare_and_draw_frame(f, &mut state);
        })
        .unwrap();

    let view = format!("{}", terminal.backend());
    insta::assert_snapshot!("state_03_120x34", view);

    // Same selection under the default view: the subagent takes the column over
    // and says whose conversation is on screen.
    state.config.ui.agent_view = pled_harness_types::config::AgentView::Replace;
    let backend = TestBackend::new(120, 34);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal
        .draw(|f| {
            prepare_and_draw_frame(f, &mut state);
        })
        .unwrap();
    let view = format!("{}", terminal.backend());
    assert!(
        view.contains("agent codegen"),
        "the takeover banner must name the agent"
    );
    insta::assert_snapshot!("state_03_replace_120x34", view);
}

#[test]
fn test_mockup_state_05_bglist() {
    let mut snapshot = make_base_snapshot();
    let prog = TaskProgress {
        current: Some(214),
        total: Some(380),
        percent: None,
        message: None,
        source: ProgressSource::Reported,
        updated_at_ms: 1500,
    };
    // A running task's rendered duration is `now - started`, so start it
    // relative to now — a fixed epoch timestamp would grow every run.
    let now = pled_harness_types::time::now_ms();
    snapshot.tasks = vec![
        make_task(
            "tsk_1",
            "cargo test --all",
            TaskStatus::Running,
            Some(prog),
            now - 214_000,
            None,
            0,
        ),
        make_task(
            "tsk_2",
            "cargo build --release",
            TaskStatus::Completed,
            None,
            1000,
            Some(183_000),
            0,
        ),
        make_task(
            "tsk_3",
            "npm run lint",
            TaskStatus::Failed,
            None,
            1100,
            Some(1200),
            3,
        ),
        make_task(
            "tsk_4",
            "tsc --noEmit",
            TaskStatus::Completed,
            None,
            1200,
            Some(13_200),
            0,
        ),
    ];

    let mut state = create_state(120, 34, snapshot);
    state.focus = Focus::Overlay(pled_harness_tui::state::Overlay::Menu {
        stack: pled_harness_tui::ui::menu::MenuStack::root(
            pled_harness_tui::ui::menu::MenuId::Background,
        ),
        ui: pled_harness_tui::ui::menu::MenuUiState::default(),
    });
    settle_focus(&mut state);

    let backend = TestBackend::new(120, 34);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal
        .draw(|f| {
            prepare_and_draw_frame(f, &mut state);
        })
        .unwrap();

    let view = format!("{}", terminal.backend());
    insta::assert_snapshot!("state_05_120x34", view);
}

#[test]
fn test_mockup_state_06_idle() {
    let mut snapshot = make_base_snapshot();
    let now = pled_harness_types::time::now_ms();
    snapshot.turn_active = false;
    for a in &mut snapshot.agents {
        a.status = AgentStatus::Finished;
        if a.id.is_main() {
            a.finished_at_ms = Some(now);
        }
    }
    snapshot.tasks.clear();

    let mut state = create_state(120, 34, snapshot);
    state.turn_active = false;
    state.rail.show_session_stats = true;

    let backend = TestBackend::new(120, 34);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal
        .draw(|f| {
            prepare_and_draw_frame(f, &mut state);
        })
        .unwrap();

    let view = format!("{}", terminal.backend());
    insta::assert_snapshot!("state_06_120x34", view);
}

#[test]
fn test_no_subagents_hides_agents_zone() {
    let mut snapshot = make_base_snapshot();
    // Keep only main agent (no subagents)
    snapshot.agents.retain(|a| a.id.is_main());
    let mut state = create_state(120, 34, snapshot);
    state.rail.show_session_stats = false;

    let backend = TestBackend::new(120, 34);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal
        .draw(|f| {
            prepare_and_draw_frame(f, &mut state);
        })
        .unwrap();

    let view = format!("{}", terminal.backend());
    assert!(!view.contains("AGENTS"));
    assert!(!view.contains("● main"));
}

#[test]
fn test_turn_ended_response_stats_rendered() {
    let snapshot = make_base_snapshot();
    let mut state = create_state(120, 34, snapshot);

    let now = Instant::now();
    // Simulate TurnEnded with usage
    state.apply_event(
        100,
        pled_harness_types::Event::TurnEnded {
            agent: AgentId::main(),
            turn: pled_harness_types::TurnId::new("trn_test"),
            usage: Some(pled_harness_types::stream::Usage {
                input_tokens: 5400,
                output_tokens: 1200,
                reasoning_tokens: 0,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
            }),
            stop: pled_harness_types::TurnStop::Completed,
        },
        now + std::time::Duration::from_millis(2400),
    );

    let backend = TestBackend::new(120, 34);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal
        .draw(|f| {
            prepare_and_draw_frame(f, &mut state);
        })
        .unwrap();

    let view = format!("{}", terminal.backend());
    let en = pled_harness_i18n::Localizer::builtin();
    let has_verb = pled_harness_tui::state::stats::PACMAN_VERB_KEYS
        .iter()
        .filter_map(|key| en.get(key, &[]))
        .any(|v| view.contains(&v));
    assert!(
        has_verb,
        "Dialog view must contain a pacman verb, but view was:\n{view}"
    );
    assert!(
        view.contains("· done "),
        "Dialog view must contain '· done ', but view was:\n{view}"
    );
    assert!(
        !view.contains("tok/s"),
        "Tokens must no longer be shown in the turn stats line"
    );
}

#[test]
fn test_snapshot_seeds_the_question_queue() {
    fn question(id: &str, text: &str) -> pled_harness_types::Question {
        pled_harness_types::Question::new(
            pled_harness_types::QuestionId::new(id),
            pled_harness_types::QuestionOrigin::new(
                AgentId::main(),
                "main",
                pled_harness_types::CallId::new(format!("call_{id}")),
            ),
            "",
            text,
            vec![
                pled_harness_types::QuestionOption::new("a", ""),
                pled_harness_types::QuestionOption::new("b", ""),
            ],
            false,
            0,
        )
        .expect("question")
    }

    // Attaching to a session with two waiting questions opens the picker on
    // the first — nothing is orphaned.
    let mut snapshot = make_base_snapshot();
    snapshot.pending_questions = vec![question("qst_1", "first?"), question("qst_2", "second?")];
    let mut state = create_state(120, 34, snapshot);
    assert!(matches!(
        state.focus,
        Focus::Overlay(pled_harness_tui::state::Overlay::QuestionPicker)
    ));
    assert_eq!(state.questions.len(), 2);
    assert_eq!(
        state.questions.current().map(|q| q.id.as_str()),
        Some("qst_1")
    );

    // A later snapshot with the queue empty closes the picker again.
    let mut snapshot = make_base_snapshot();
    snapshot.pending_questions = Vec::new();
    state.apply_client_event(
        ClientEvent::Snapshot {
            context: ClientEventContext::unscoped(),
            snapshot,
        },
        Instant::now(),
    );
    assert!(state.questions.is_empty());
    assert_eq!(state.focus, Focus::Normal);
}

#[test]
fn w128_tui_prompt_and_recovery_queues_are_bounded() {
    let mut state = AppState::new(Config::default(), "test".into(), 100, 30);
    for index in 0..128 {
        assert_eq!(
            state.input.queue_push(format!("prompt-{index}")),
            index < pled_harness_tui::state::input::PROMPT_QUEUE_CAP
        );
    }
    assert_eq!(
        state.input.prompt_queue.len(),
        pled_harness_tui::state::input::PROMPT_QUEUE_CAP
    );
    assert_eq!(
        state.input.prompt_queue.front().map(String::as_str),
        Some("prompt-0")
    );
    assert_eq!(
        state.input.prompt_queue.back().map(String::as_str),
        Some("prompt-15")
    );

    for index in 0..17 {
        let request = Request::UserMessage {
            text: format!("sequence-{index}"),
            images: Vec::new(),
            message_id: None,
            attachments: Vec::new(),
        };
        assert_eq!(
            state.session.queue_sequence(PromptBatch::single(request)),
            index < 16
        );
    }
    assert_eq!(state.session.pending_sequences.len(), 16);

    let context = state.session_context();
    for index in 0..17 {
        state.session.begin_user_message(
            context.clone(),
            Request::UserMessage {
                text: format!("retry-{index}"),
                images: Vec::new(),
                message_id: None,
                attachments: Vec::new(),
            },
        );
    }
    state.session.fail_in_flight_user_messages();
    assert_eq!(state.session.retry_requests.len(), 16);
    let first = state
        .session
        .retry_requests
        .front()
        .and_then(|batch| batch.requests.first());
    assert!(matches!(
        first,
        Some(Request::UserMessage { text, .. }) if text == "retry-1"
    ));
}

#[test]
fn w128_restart_recovery_orders_snapshot_and_discards_old_events() {
    let target = SessionId::new("ses_w128_restart");
    let mut snapshot = make_base_snapshot();
    snapshot.meta.id = target.clone();
    snapshot.seq = 0;
    snapshot.transcript.clear();
    snapshot.turn_active = false;
    snapshot.active_turn = None;
    snapshot.terminal_turn = None;
    snapshot.terminal_error = None;

    let mut state = AppState::new(Config::default(), "test".into(), 100, 30);
    let _pending_context = state.begin_attach(Attach::Resume {
        session: target.clone(),
    });
    state.set_pending_attach_client_epoch(1).unwrap();
    let old_context = ClientEventContext {
        connection_epoch: 1,
        session_epoch: 1,
        session: Some(target.clone()),
    };
    let now = Instant::now();
    assert!(!state.apply_client_event(
        ClientEvent::Event {
            context: old_context.clone(),
            seq: 1,
            event: pled_harness_types::Event::Toast {
                level: pled_harness_types::ToastLevel::Info,
                title: "stale".into(),
                detail: None,
            },
        },
        now,
    ));
    assert_eq!(state.session.buffered_event_count(), 1);
    assert!(state.apply_client_event(
        ClientEvent::Disconnected {
            context: old_context.clone(),
            reason: "lost".into(),
        },
        now,
    ));
    assert!(state.apply_client_event(
        ClientEvent::Reconnecting {
            context: old_context.clone(),
            attempt: 1,
        },
        now,
    ));
    let new_context = ClientEventContext {
        connection_epoch: 2,
        session_epoch: 1,
        session: Some(target.clone()),
    };
    assert!(state.apply_client_event(
        ClientEvent::Connected {
            context: new_context.clone(),
            daemon_version: "test".into(),
            pid: 1,
            version_change: None,
        },
        now,
    ));
    let mut fresh_snapshot = snapshot;
    fresh_snapshot.seq = 1;
    assert!(state.apply_client_event(
        ClientEvent::Snapshot {
            context: new_context.clone(),
            snapshot: fresh_snapshot,
        },
        now,
    ));
    assert!(state.pending_attach_token().is_none());
    assert!(!state.toasts.iter().any(|toast| toast.title == "stale"));
    assert_eq!(state.last_event_seq, Some(1));
    assert!(state.apply_client_event(
        ClientEvent::Event {
            context: new_context,
            seq: 2,
            event: pled_harness_types::Event::Toast {
                level: pled_harness_types::ToastLevel::Info,
                title: "fresh".into(),
                detail: None,
            },
        },
        now,
    ));
    assert_eq!(state.last_event_seq, Some(2));
    assert!(!state.apply_client_event(
        ClientEvent::Event {
            context: old_context,
            seq: 3,
            event: pled_harness_types::Event::Toast {
                level: pled_harness_types::ToastLevel::Info,
                title: "late".into(),
                detail: None,
            },
        },
        now,
    ));
    assert_eq!(state.last_event_seq, Some(2));
}

#[test]
fn w128_tui_delta_burst_coalesces_into_one_cell() {
    let mut snapshot = make_base_snapshot();
    snapshot.seq = 10;
    snapshot.turn_active = true;
    snapshot.transcript = vec![TranscriptItem {
        seq: 11,
        agent: AgentId::main(),
        ts_ms: 0,
        kind: TranscriptKind::Assistant {
            text: String::new(),
            complete: false,
        },
    }];
    let mut state = create_state(120, 34, snapshot);
    let session = state.meta.as_ref().unwrap().id.clone();
    state.event_connection_epoch = 1;
    state.event_session_epoch = 1;
    let context = ClientEventContext {
        connection_epoch: 1,
        session_epoch: 1,
        session: Some(session),
    };
    let mut expected = String::new();
    for index in 0..128 {
        let text = format!("d{index}");
        expected.push_str(&text);
        assert!(state.apply_client_event(
            ClientEvent::Event {
                context: context.clone(),
                seq: 11 + index as u64,
                event: pled_harness_types::Event::TextDelta {
                    agent: AgentId::main(),
                    item_seq: 11,
                    text,
                },
            },
            Instant::now(),
        ));
    }
    state.transcript.flush_stream();
    let cell = state
        .transcript
        .cells
        .iter()
        .find(|cell| cell.id == 11)
        .unwrap();
    let CellKind::Item(TranscriptKind::Assistant { text, .. }) = &cell.kind else {
        panic!("delta burst did not stay in the assistant cell")
    };
    assert_eq!(text, &expected);
    assert_eq!(state.last_event_seq, Some(138));
}

/// The model palette open on the session's route, at the smallest and the
/// usual terminal size: centred on the frame, every row inside the box.
fn palette_view(cols: u16, rows: u16) -> String {
    use pled_harness_types::{AuthState, ModelInfo, Pricing, ProviderAuthInfo};
    let mut state = create_state(cols, rows, make_base_snapshot());
    let priced = |provider: &str, id: &str, name: &str, input: f64, output: f64| ModelInfo {
        route: ModelRoute::new(provider, id),
        display_name: name.to_string(),
        context_window: Some(200_000),
        supports_reasoning: true,
        supports_vision: true,
        supported_efforts: Some(vec![
            Effort::Low,
            Effort::Medium,
            Effort::High,
            Effort::XHigh,
        ]),
        pricing: Some(Pricing {
            input_per_m: input,
            output_per_m: output,
            cache_read_per_m: None,
            cache_write_per_m: None,
            ..Pricing::default()
        }),
        ..Default::default()
    };
    state.models = vec![
        priced(
            "anthropic",
            "claude-3-7-sonnet",
            "Claude Sonnet 3.7",
            3.0,
            15.0,
        ),
        priced("anthropic", "claude-opus-5", "Claude Opus 5", 15.0, 75.0),
        priced("bubna", "gemini-3.8-flash", "Gemini 3.8 Flash", 0.25, 1.5),
    ];
    let auth = |id: &str, name: &str, state: AuthState| ProviderAuthInfo {
        id: id.to_string(),
        display_name: name.to_string(),
        auth_kind: "oauth".to_string(),
        detail: String::new(),
        recommended: false,
        state,
        accounts: Vec::new(),
        active: None,
    };
    state.auth_providers = vec![
        auth("anthropic", "Anthropic", AuthState::Configured),
        auth("openrouter", "OpenRouter", AuthState::NotConfigured),
    ];
    state.model_flags.clear();
    state.recent_models = vec!["anthropic/claude-opus-5".to_string()];
    pled_harness_tui::commands::execute(&mut state, "/model");
    settle_focus(&mut state);

    let mut terminal = Terminal::new(TestBackend::new(cols, rows)).unwrap();
    terminal
        .draw(|f| {
            prepare_and_draw_frame(f, &mut state);
        })
        .unwrap();
    let buffer = terminal.backend().buffer().clone();
    // A full-screen overlay: the whole screen less a column each side.
    let symbol = |x: u16, y: u16| buffer.cell((x, y)).map(|c| c.symbol().to_string());
    assert_eq!(symbol(1, 0).as_deref(), Some("╭"), "{cols}x{rows}");
    assert_eq!(symbol(cols - 2, 0).as_deref(), Some("╮"), "{cols}x{rows}");
    assert_eq!(symbol(1, rows - 1).as_deref(), Some("╰"), "{cols}x{rows}");
    assert_eq!(
        symbol(cols - 2, rows - 1).as_deref(),
        Some("╯"),
        "{cols}x{rows}"
    );
    format!("{}", terminal.backend())
}

#[test]
fn test_model_palette_60x20() {
    let view = palette_view(60, 20);
    assert!(view.contains("Models"), "{view}");
    assert!(view.contains("All models · 3 models"), "{view}");
    assert!(view.contains("Kind:"), "{view}");
    insta::assert_snapshot!("model_palette_60x20", view);
}

#[test]
fn test_model_palette_120x34() {
    let view = palette_view(120, 34);
    for needle in [
        "Models",
        "Roles",
        "All models",
        "● anthropic",
        "○ openrouter",
        "Kind:",
        "$3/15",
        "use or assign",
    ] {
        assert!(view.contains(needle), "missing {needle}: {view}");
    }
    insta::assert_snapshot!("model_palette_120x34", view);
}

/// Consecutive exploration calls fold into one group; a failed read ends the
/// group and keeps its own cell; the next run folds again, running last.
#[test]
fn test_explore_group_120x34() {
    let mut snapshot = make_base_snapshot();
    let call =
        |seq: u64, name: &str, arg: &str, status: ToolStatus, preview: &str| TranscriptItem {
            seq,
            agent: AgentId::main(),
            ts_ms: 1020 + seq,
            kind: TranscriptKind::ToolCall {
                call_id: format!("call_{seq}").as_str().into(),
                name: name.into(),
                title: format!("{name} {arg}"),
                intent: None,
                status,
                preview: preview.into(),
                diff: None,
                duration_ms: Some(4),
                task: None,
            },
        };
    snapshot.transcript.extend([
        call(
            4,
            "read",
            "crates/pled-harness-tui/src/ui/input.rs",
            ToolStatus::Ok,
            "     1\tuse a;\n     2\tuse b;\n     3\tfn x() {}",
        ),
        call(
            5,
            "grep",
            "\"prompt_frame\"",
            ToolStatus::Ok,
            "a.rs:1:x\nb.rs:2:y\nc.rs:3:z\nd.rs:4:w",
        ),
        call(
            6,
            "ls",
            "crates/pled-harness-tui/src",
            ToolStatus::Ok,
            "ui/\nstate/\nlib.rs (2 KB)",
        ),
        call(
            7,
            "read",
            "crates/pled-harness-tui/src/gone.rs",
            ToolStatus::Error,
            "no such file: crates/pled-harness-tui/src/gone.rs",
        ),
        call(
            8,
            "glob",
            "\"**/layout*.rs\"",
            ToolStatus::Ok,
            "crates/pled-harness-tui/src/layout.rs",
        ),
        call(
            9,
            "read",
            "crates/pled-harness-tui/src/layout.rs",
            ToolStatus::Running,
            "",
        ),
    ]);
    let mut state = create_state(120, 34, snapshot);

    let backend = TestBackend::new(120, 34);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal
        .draw(|f| {
            prepare_and_draw_frame(f, &mut state);
        })
        .unwrap();

    let view = format!("{}", terminal.backend());
    assert_eq!(view.matches(" explore  ").count(), 2, "{view}");
    insta::assert_snapshot!("explore_group_120x34", view);
}

/// `mockMain` (the approved redesign mockup) at its own size: the header
/// row, the user band, the cards, the notice, the prompt, the plain status
/// row and the rail. The text is the snapshot; the colours that carry the
/// design are checked cell by cell.
#[test]
fn test_mockup_main_screen_120x39() {
    let mut state = create_state(120, 39, make_mockup_snapshot());
    state.input.text = "now restyle the settings screen the same way".into();
    state.input.cursor = state.input.text.len();

    let backend = TestBackend::new(120, 39);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut layout = ScreenLayout::default();
    terminal
        .draw(|f| {
            layout = prepare_and_draw_frame(f, &mut state);
        })
        .unwrap();
    let buffer = terminal.backend().buffer().clone();
    let theme = pled_harness_render::Theme::truecolor();
    let cell = |x: u16, y: u16| buffer.cell((x, y)).unwrap().clone();
    let row = |y: u16| -> String { (0..120).map(|x| cell(x, y).symbol().to_string()).collect() };

    assert_eq!(layout.dialog.width, 87);
    assert!(row(0).starts_with(" pled  ~/Documents/zed/codeapp  dev  ·  session 3f2a"));
    assert_eq!(cell(1, 0).fg, theme.accent.fg.unwrap());
    // The user band: the bar on the surface, the text in the bold colour.
    assert_eq!(cell(0, 2).symbol(), "▌");
    assert_eq!(cell(0, 2).fg, theme.user_bar.fg.unwrap());
    for x in [0, 1, 40, 86] {
        assert_eq!(cell(x, 3).bg, theme.surface.bg.unwrap(), "band at {x}");
    }
    assert_eq!(cell(2, 3).fg, theme.bold.fg.unwrap());
    assert_eq!(
        cell(87, 3).bg,
        ratatui::style::Color::Reset,
        "the band ends at the dialog"
    );
    // The rail separator is faint on every row.
    for y in 0..39 {
        assert_eq!(cell(88, y).symbol(), "│", "row {y}");
        assert_eq!(cell(88, y).fg, theme.faint.fg.unwrap(), "row {y}");
    }
    // The status row has no background anywhere.
    let status_y = layout.footer.y;
    assert!(
        row(status_y).starts_with("opus-5.5 ◒ high  │  dev  │  ctx ▰▰▰▰▱▱▱▱▱▱ 42% of 1M  │  $0.84")
    );
    for x in 0..87 {
        assert_eq!(
            cell(x, status_y).bg,
            ratatui::style::Color::Reset,
            "status col {x}"
        );
    }
    assert!(row(status_y + 1).contains("search · alt+p models"));

    let view = format!("{}", terminal.backend());
    insta::assert_snapshot!("main_screen_120x39", view);
}
