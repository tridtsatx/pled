//! TUI-side integration tests split out from modules moved into `pled-harness-app`.
//!
//! These tests exercise ratatui/crossterm/overlay/focus/dialog-layout behavior
//! alongside the shared `pled-harness-app` state and commands.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pled_harness_client::{ClientEvent, ClientEventContext};
use pled_harness_types::model::{Effort, ModelRoute};
use pled_harness_types::state::{AgentKind, AgentStatus, Mode};
use pled_harness_types::{
    AgentId, AgentInfo, Config, Event, ModelInfo, ModelKind, Plan, SessionId, SessionMeta,
    SessionSnapshot, TranscriptItem, TranscriptKind, UsageTotals,
};
use tempfile::tempdir;

use crate::at_complete::{AtCandidate, complete_at_path};
use crate::file_index::FileIndex;
use crate::state::transcript::{HeaderInfo, MascotKind, Transcript};
use crate::state::{AppState, Connection, Focus, Overlay, PanelTarget};

fn at_paths(candidates: &[AtCandidate]) -> Vec<&str> {
    candidates.iter().map(|c| c.path.as_str()).collect()
}

#[test]
fn test_accepting_directory_keeps_popup_open() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("subdir")).unwrap();
    fs::write(root.join("subdir").join("nested.txt"), "hello").unwrap();
    let index = FileIndex::build(root);

    let mut state = AppState::new(Config::default(), "0.1.0".to_string(), 80, 24);
    state.cwd = root.to_path_buf();
    state.input.text = "read @sub".to_string();
    state.input.cursor = 9;

    let key = crate::state::input::AtKey {
        query: "sub".to_string(),
        cursor_byte: 9,
        cwd: root.to_path_buf(),
    };
    let cands = complete_at_path(&key.query, &index);
    state.input.at_comp.set_want(Some(key.clone()));
    assert_eq!(state.input.at_comp.claim_want(), Some(key.clone()));
    state.input.at_comp.finish_scan(key, cands);

    let key = KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE);
    let actions = crate::keys::handle_key(&mut state, key, Instant::now());
    assert!(actions.is_empty());

    assert_eq!(state.input.text, "read @subdir/");
    assert!(!state.input.at_closed);

    let byte_cursor =
        crate::state::input::char_to_byte_index(&state.input.text, state.input.cursor);
    let q = pled_harness_types::at_ref::find_active_query(&state.input.text, byte_cursor).unwrap();
    assert_eq!(q.query, "subdir/");

    let nested_candidates = complete_at_path(&q.query, &index);
    assert_eq!(at_paths(&nested_candidates), vec!["subdir/nested.txt"]);
}

#[test]
fn test_non_zero_exit_is_visible() {
    let opts = pled_harness_render::RenderOptions::new(80, false);
    let kind = TranscriptKind::BashCommand {
        command: "false".to_string(),
        output: "failure\n".to_string(),
        exit_code: Some(1),
        truncated: false,
    };
    let lines = crate::ui::dialog::render_item(&kind, None, &opts, 0);
    let full_rendered: String = lines
        .iter()
        .flat_map(|l| l.spans.iter().map(|s| s.content.as_ref()))
        .collect();
    assert!(full_rendered.contains("Exited with code 1"));
    assert!(full_rendered.contains("failure"));
}

#[test]
fn test_enter_in_bash_mode_runs_instead_of_sending() {
    let mut state = AppState::new(Config::default(), "0.1.0".to_string(), 80, 24);
    state.input.text = "!cargo test".to_string();
    state.input.cursor = 11;

    let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
    let actions = crate::keys::handle_key(&mut state, key, Instant::now());

    assert_eq!(actions.len(), 1);
    match &actions[0] {
        crate::keys::Action::RunBashCaptured { command } => {
            assert_eq!(command, "cargo test");
        }
        other => panic!("expected Action::RunBashCaptured, got {other:?}"),
    }
}

#[test]
fn model_ambiguous_name_opens_the_palette_on_the_query_in_tui() {
    let mut state = AppState::new(Config::default(), "0.1.0".into(), 120, 34);
    state.models = vec![
        ModelInfo {
            route: ModelRoute::new("a", "gpt-5.5"),
            display_name: "gpt-5.5".to_string(),
            kind: ModelKind::Chat,
            ..Default::default()
        },
        ModelInfo {
            route: ModelRoute::new("b", "gpt-5.5"),
            display_name: "gpt-5.5".to_string(),
            kind: ModelKind::Chat,
            ..Default::default()
        },
    ];
    crate::commands::execute(&mut state, "/model gpt-5.5");
    let Focus::Overlay(Overlay::ModelPalette { palette }) = &state.focus else {
        panic!("palette not open: {:?}", state.focus);
    };
    assert_eq!(palette.query, "gpt-5.5");
}

#[test]
fn a_selected_subagent_replaces_the_chat_via_tui_focus() {
    use pled_harness_types::config::AgentView;

    let mut state = AppState::new(Config::default(), "0.0.0".into(), 100, 30);
    assert_eq!(state.config.ui.agent_view, AgentView::Replace);
    assert!(!state.agent_replaces_dialog());

    state.focus = Focus::Panel {
        target: PanelTarget::Agent(AgentId::new("agt_1")),
        follow: false,
        follow_paused: false,
    };
    assert!(state.agent_replaces_dialog());

    state.config.ui.agent_view = AgentView::Panel;
    assert!(!state.agent_replaces_dialog());
}

#[test]
fn leaving_slot_resets_tui_session_fields() {
    let mut state = AppState::new(Config::default(), "test".into(), 100, 30);
    state.focus = Focus::Overlay(Overlay::QuestionPicker);
    state.selection.active = true;
    state.selection.dragging = true;
    state
        .image_strip
        .cells
        .want(&crate::state::image_cache::ImageKey {
            src: crate::state::image_cache::ImageSrc::File("/tmp/x.png".into()),
            cols: 20,
            rows: 6,
        });

    state.leave_active_slot();

    assert_eq!(state.focus, Focus::Normal);
    assert!(!state.selection.active);
    assert!(state.image_strip.cells.take_wants().is_empty());
}

#[test]
fn the_schedule_shows_the_next_run_as_local_time() {
    use crate::ui::rail_session::next_run_label;
    use chrono::{FixedOffset, TimeZone};
    let tz = FixedOffset::east_opt(3 * 3600).expect("valid offset");
    let ms = |d, h, m| {
        let t = tz.with_ymd_and_hms(2026, 10, d, h, m, 0).single();
        u64::try_from(t.expect("valid time").timestamp_millis()).expect("after epoch")
    };
    let now = ms(9, 13, 30);
    assert_eq!(
        next_run_label(ms(9, 14, 5), now, &tz).as_deref(),
        Some("at 14:05")
    );
    assert_eq!(
        next_run_label(ms(10, 0, 5), now, &tz).as_deref(),
        Some("Sat 00:05")
    );
    assert_eq!(
        next_run_label(ms(15, 9, 0), now, &tz).as_deref(),
        Some("Thu 09:00")
    );
    assert_eq!(
        next_run_label(ms(16, 9, 0), now, &tz).as_deref(),
        Some("Oct 16")
    );
}

#[test]
fn a_visible_schedule_arms_no_wakeup() {
    use ratatui::{Terminal, backend::TestBackend};
    let mut state = AppState::new(Config::default(), "t".into(), 120, 34);
    let now_ms = pled_harness_types::time::now_ms();
    state.rail.upsert_cron_job(pled_harness_types::CronJob {
        id: pled_harness_types::CronJobId::new("nightly"),
        name: "nightly".to_string(),
        schedule: pled_harness_types::CronSchedule::every(3600),
        prompt: "x".to_string(),
        enabled: true,
        created_at_ms: 0,
        last_run_ms: None,
        next_run_ms: Some(now_ms + 30_000),
        last_status: None,
    });
    let mut terminal = Terminal::new(TestBackend::new(120, 34)).expect("test backend");
    terminal
        .draw(|f| {
            let prepared = crate::ui::prepare_frame(f.area(), &mut state, Instant::now());
            crate::ui::draw(f, &state, &prepared);
        })
        .expect("draw");
    let buf = terminal.backend().buffer();
    let screen: String = buf.content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("nightly"), "the schedule row is on screen");
    assert!(!screen.contains("in 30s") && !screen.contains("in 29s"));

    let now = Instant::now() + Duration::from_millis(crate::state::WELCOME_ANIM_MS);
    assert!(!state.needs_second_tick());
    assert!(!state.needs_anim_tick(now));
    assert!(!state.needs_stream_tick());
    assert!(!state.fast_anim_active(now));
}

#[test]
fn the_background_fit_draws_schedule_rows_only_where_they_fit() {
    use crate::ui::rail_session::background_fit;
    assert_eq!(background_fit(2, 0, 1).schedule_shown, Some(1));
    assert_eq!(background_fit(5, 0, 4).schedule_shown, Some(4));
    assert_eq!(background_fit(5, 0, 6).schedule_shown, Some(3));
    assert_eq!(background_fit(2, 0, 3).schedule_shown, Some(0));
    assert_eq!(background_fit(1, 0, 1).schedule_shown, None);
    let fit = background_fit(5, 4, 1);
    assert_eq!((fit.tasks_shown, fit.tasks_more), (4, false));
    assert_eq!(fit.schedule_shown, None);
    let fit = background_fit(5, 9, 1);
    assert_eq!((fit.tasks_shown, fit.tasks_more), (3, true));
    assert_eq!(fit.schedule_shown, None);
}

fn three_line_item(seq: u64) -> TranscriptItem {
    TranscriptItem {
        seq,
        agent: AgentId::main(),
        ts_ms: seq,
        kind: TranscriptKind::User {
            text: format!("{seq} first\n{seq} second\n{seq} third"),
        },
    }
}

fn top_of_view(t: &Transcript) -> Option<(u64, usize)> {
    let line = t.first_visible_line;
    let id = t.cell_at_line(line)?;
    let (_, start, _) = t.cell_lines.iter().find(|(cell, _, _)| *cell == id)?;
    Some((id, line - start))
}

#[test]
fn prepend_keeps_a_multiline_anchor_at_the_same_viewport_position() {
    let page: Vec<_> = (7..9)
        .map(|seq| TranscriptItem {
            seq,
            agent: AgentId::main(),
            ts_ms: seq,
            kind: TranscriptKind::User {
                text: format!("{seq} first\n{seq} second"),
            },
        })
        .collect();
    let opts = pled_harness_render::RenderOptions::new(30, false);
    let mut expected = Transcript::new(16);
    expected.reset(page.clone(), false);
    let expected_shift = crate::ui::dialog::plain_lines(
        &mut expected,
        30,
        &opts,
        0,
        0,
        crate::ui::dialog::PlainWindow {
            lines: None,
            max_bytes: crate::state::selection::MAX_SELECTION_BYTES,
        },
    )
    .lines
    .len();

    let mut t = Transcript::new(16);
    t.reset(
        (10..13)
            .map(|seq| TranscriptItem {
                seq,
                agent: AgentId::main(),
                ts_ms: seq,
                kind: TranscriptKind::User {
                    text: format!("{seq} first\n{seq} second"),
                },
            })
            .collect(),
        true,
    );
    let area = ratatui::layout::Rect::new(0, 0, 30, 2);
    crate::ui::dialog::prepare(area, &mut t, &opts, 0, 0);
    t.scroll_to_top();
    let before = t.cell_screen_position(10, 2);
    assert_eq!(before, Some(0));

    let page_len = page.len();
    let shift = t.prepend(page, false);
    assert_eq!(shift, expected_shift);
    assert!(shift > page_len);

    crate::ui::dialog::prepare(area, &mut t, &opts, 0, 0);
    assert_eq!(t.cell_screen_position(10, 2), before);
}

#[test]
fn test_lazy_loader_prepend_keeps_anchored_cell_position() {
    let mut t = Transcript::new(500);
    let initial_items: Vec<TranscriptItem> = (10..30)
        .map(|i| TranscriptItem {
            seq: i,
            agent: AgentId::main(),
            ts_ms: i * 10,
            kind: TranscriptKind::Assistant {
                text: String::new(),
                complete: true,
            },
        })
        .collect();

    t.reset(initial_items, true);
    let opts = pled_harness_render::RenderOptions::new(80, false);
    let area = ratatui::layout::Rect::new(0, 0, 80, 10);
    crate::ui::dialog::prepare(area, &mut t, &opts, 0, 0);
    t.scroll_to_top();

    let anchor_id = 10;
    let pos_before = t.cell_screen_position(anchor_id, area.height as usize);
    assert_eq!(pos_before, Some(0));

    let mid_id = 15;
    let pos_mid_before = t.cell_screen_position(mid_id, area.height as usize);
    assert_eq!(pos_mid_before, Some(5));

    let older: Vec<TranscriptItem> = (0..10)
        .map(|i| TranscriptItem {
            seq: i,
            agent: AgentId::main(),
            ts_ms: i * 10,
            kind: TranscriptKind::Assistant {
                text: String::new(),
                complete: true,
            },
        })
        .collect();
    t.prepend(older, false);
    crate::ui::dialog::prepare(area, &mut t, &opts, 0, 0);

    assert_eq!(
        t.cell_screen_position(anchor_id, area.height as usize),
        pos_before
    );
    assert_eq!(
        t.cell_screen_position(mid_id, area.height as usize),
        pos_mid_before
    );
}

#[test]
fn a_scrolled_up_view_stays_on_its_text_while_content_arrives() {
    let opts = pled_harness_render::RenderOptions::new(30, false);
    let area = ratatui::layout::Rect::new(0, 0, 30, 4);
    let mut t = Transcript::new(64);
    t.reset((1..=10).map(three_line_item).collect(), false);
    crate::ui::dialog::prepare(area, &mut t, &opts, 0, 0);
    t.scroll_by(5);
    crate::ui::dialog::prepare(area, &mut t, &opts, 0, 0);
    let before = top_of_view(&t);
    let scroll_before = t.scroll_from_bottom;
    assert!(before.is_some());

    t.upsert(three_line_item(11), Instant::now());
    crate::ui::dialog::prepare(area, &mut t, &opts, 0, 0);

    assert_eq!(top_of_view(&t), before);
    assert!(t.scroll_from_bottom > scroll_before);
}

#[test]
fn a_view_scrolled_to_the_header_stays_at_the_top_while_content_arrives() {
    let opts = pled_harness_render::RenderOptions::new(30, false);
    let area = ratatui::layout::Rect::new(0, 0, 30, 4);
    let mut t = Transcript::new(64);
    t.reset((1..=10).map(three_line_item).collect(), false);
    t.set_header(HeaderInfo {
        version: "0.1.0".into(),
        day: 0,
        mascot: MascotKind::Pacman,
        truecolor: true,
        place: Default::default(),
    });
    crate::ui::dialog::prepare(area, &mut t, &opts, 0, 0);
    t.scroll_to_top();
    crate::ui::dialog::prepare(area, &mut t, &opts, 0, 0);
    assert_eq!(t.first_visible_line, 0);
    assert!(t.cell_lines.first().is_some_and(|(_, start, _)| *start > 0));

    t.upsert(three_line_item(11), Instant::now());
    crate::ui::dialog::prepare(area, &mut t, &opts, 0, 0);
    assert_eq!(t.first_visible_line, 0);
}

fn tui_attached_state() -> AppState {
    let mut state = AppState::new(Config::default(), "1.0.0".to_string(), 120, 34);
    state.meta = Some(SessionMeta {
        name: Some("test".into()),
        created_at_ms: 1,
        updated_at_ms: 1,
        effort: Effort::High,
        mode: Mode::Build,
        ..SessionMeta::new(
            SessionId::new("ses_test"),
            PathBuf::from("/tmp"),
            ModelRoute::new("prov", "model"),
        )
    });
    state.connection = Connection::Connected;
    state.event_connection_epoch = 1;
    state.event_session_epoch = 1;
    state.awaiting_snapshot = false;
    state
}

fn tui_event_context() -> ClientEventContext {
    ClientEventContext {
        connection_epoch: 1,
        session_epoch: 1,
        session: Some(SessionId::new("ses_test")),
    }
}

fn tui_sub_agent(id: &str, status: AgentStatus) -> AgentInfo {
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
        model: ModelRoute::new("prov", "model"),
        effort: Effort::High,
        parent: Some(AgentId::main()),
        summary: None,
        error: None,
    }
}

#[test]
fn tui_event_hooks_wire_focus_selection_overlays_and_files_menu() {
    let mut state = tui_attached_state();
    let id = AgentId::new("agt_sub1");
    state.awaiting_snapshot = true;
    state.focus = Focus::Panel {
        target: PanelTarget::Agent(id.clone()),
        follow: true,
        follow_paused: false,
    };
    let now = Instant::now();
    assert!(!state.apply_client_event(
        ClientEvent::Event {
            context: tui_event_context(),
            seq: 1,
            event: Event::ItemAdded(TranscriptItem {
                seq: 1,
                agent: id.clone(),
                ts_ms: 1,
                kind: TranscriptKind::Assistant {
                    text: String::new(),
                    complete: false,
                },
            }),
        },
        now,
    ));
    let snap = SessionSnapshot {
        meta: state.meta.clone().unwrap(),
        agents: vec![],
        next_agent: None,
        plan: Plan::default(),
        tasks: vec![],
        usage: UsageTotals::default(),
        transcript: vec![],
        has_more_history: false,
        pending_permissions: vec![],
        pending_questions: vec![],
        turn_active: false,
        active_turn: None,
        terminal_turn: None,
        terminal_error: None,
        cron_jobs: vec![],
        monitors: vec![],
        instructions: Default::default(),
        seq: 0,
    };
    assert!(state.apply_client_event(
        ClientEvent::Snapshot {
            context: tui_event_context(),
            snapshot: snap,
        },
        now,
    ));
    assert!(!state.panel.agent_transcript.cells.is_empty());

    // ContextCleared resets TUI focus and selection.
    state.selection.active = true;
    state.apply_event(2, Event::ContextCleared, now);
    assert!(!state.selection.is_active());
    assert!(matches!(state.focus, Focus::Normal));

    // Session switch keeps analyze_mode so open_analyze still opens the overlay.
    state.analyze_mode = true;
    state.leave_active_slot();
    state.open_analyze();
    assert!(matches!(
        state.focus,
        Focus::Overlay(Overlay::Analyze { .. })
    ));

    // Open overlay and Files menu visibility hooks.
    let mut s = AppState::new(Config::default(), "0.1.0".into(), 80, 24);
    for aid in ["sub-1", "sub-2", "sub-3"] {
        s.rail
            .upsert_agent(tui_sub_agent(aid, AgentStatus::Thinking));
    }
    s.rail.drawn_agents = Some(0..1);
    s.focus = Focus::Overlay(Overlay::RailOverlay {
        selected: AgentId::new("sub-3"),
    });
    let mut info = tui_sub_agent("sub-3", AgentStatus::Thinking);
    info.activity = Some("reading".into());
    assert!(crate::state::events::apply_event(
        &mut s,
        0,
        Event::AgentUpdated(info),
        now,
    ));

    let mut files_s = AppState::new(Config::default(), "0.1.0".into(), 80, 24);
    let call = |seq: u64| {
        Event::ItemAdded(TranscriptItem {
            seq,
            agent: AgentId::new("sub-1"),
            ts_ms: 1,
            kind: TranscriptKind::ToolCall {
                call_id: pled_harness_types::CallId::new(format!("call_{seq}")),
                name: "read".into(),
                title: "read src/lib.rs".into(),
                intent: None,
                status: pled_harness_types::transcript::ToolStatus::Ok,
                preview: String::new(),
                diff: None,
                duration_ms: Some(1),
                task: None,
            },
        })
    };
    assert!(!crate::state::events::apply_event(
        &mut files_s,
        0,
        call(1),
        now
    ));
    crate::keys_menu::open(&mut files_s, crate::ui::menu::MenuId::Files);
    assert!(crate::state::events::apply_event(
        &mut files_s,
        0,
        call(2),
        now
    ));
}

/// A resync that fires after a turn ended (the daemon's snapshot names the
/// terminal turn the client already holds) used to leave the turn boundary
/// raised for good: the next prompt showed as queued and was never sent.
#[test]
fn prompt_after_a_finished_turn_is_sent_not_queued_when_a_resync_follows_it() {
    let mut state = tui_attached_state();
    let turn = pled_harness_types::TurnId::new("turn_1");
    state.session.observe_turn_started_for(Some(&turn));
    state.session.reconcile_turn_fence(false, None, Some(&turn));

    // The resync's request step fails what is in flight; the snapshot that
    // answers it carries the same terminal turn and no active one.
    state.session.fail_in_flight_user_messages();
    assert!(state.turn_boundary_pending);
    state.session.reconcile_turn_fence(false, None, Some(&turn));

    state.input.text = "next".to_string();
    state.input.cursor = 4;
    let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
    let actions = crate::keys::handle_key(&mut state, key, Instant::now());

    assert!(state.input.prompt_queue.is_empty(), "the prompt was queued");
    match actions.as_slice() {
        [crate::keys::Action::Send(pled_harness_types::Request::UserMessage { text, .. })] => {
            assert_eq!(text, "next");
        }
        other => panic!("expected a sent user message, got {other:?}"),
    }
}
