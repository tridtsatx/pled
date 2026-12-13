//! Frame preparation, read-only rendering and focus transitions.

use std::time::{Duration, Instant};

use pled_harness_types::state::{AgentKind, AgentStatus};
use pled_harness_types::{
    AgentId, AgentInfo, Config, Effort, ModelRoute, TranscriptItem, TranscriptKind,
};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::*;

fn prepare_and_draw_frame(frame: &mut Frame<'_>, state: &mut AppState) {
    let prepared = prepare_frame(frame.area(), state, Instant::now());
    draw(frame, state, &prepared);
}

fn regression_state(cursor: usize, follow: bool, started_at: Instant) -> AppState {
    let mut config = Config::default();
    config.ui.agent_view = pled_harness_types::config::AgentView::Panel;
    let mut state = AppState::new(config, "test".into(), 100, 30);
    state.mascot = crate::ui::mascot::MascotKind::Pacman;
    state.started_at = started_at;
    state.input.text = "0\n1\n2\n3\n4\n5\n6\n7".into();
    state.input.cursor = cursor;
    state.input.input_scroll = 99;
    let target = crate::state::PanelTarget::Agent(AgentId::main());
    state.panel.target = Some(target.clone());
    state.focus = Focus::Panel {
        target,
        follow,
        follow_paused: false,
    };
    state.panel.agent_transcript.reset(
        (1_u64..=20)
            .map(|seq| TranscriptItem {
                seq,
                agent: AgentId::main(),
                ts_ms: seq * 1_000,
                kind: TranscriptKind::User {
                    text: format!("panel line {seq}"),
                },
            })
            .collect(),
        false,
    );
    state.panel.agent_transcript.scroll_from_bottom = 12;
    state
}

fn finished_agent(id: &str, started_at_ms: u64) -> AgentInfo {
    AgentInfo {
        id: AgentId::new(id),
        name: id.to_string(),
        kind: AgentKind::Sub,
        status: AgentStatus::Finished,
        activity: None,
        started_at_ms,
        finished_at_ms: Some(started_at_ms + 1_000),
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("test", "model"),
        effort: Effort::High,
        parent: Some(AgentId::main()),
        summary: None,
        error: None,
    }
}

#[test]
fn focus_key_distinguishes_layers_not_indexes() {
    assert_eq!(focus_key(&Focus::Normal), 0);
    assert_eq!(focus_key(&Focus::SelectAgent { index: 2 }), 1);
    assert_ne!(
        focus_key(&Focus::Overlay(Overlay::ModelPalette {
            palette: Default::default(),
        })),
        focus_key(&Focus::Overlay(Overlay::RailOverlay {
            selected: pled_harness_types::AgentId::main(),
        }))
    );
    // Index changes inside one picker keep the key — no replayed unfold.
    assert_eq!(
        focus_key(&Focus::Overlay(Overlay::EffortPicker { index: 0 })),
        focus_key(&Focus::Overlay(Overlay::EffortPicker { index: 4 }))
    );
    assert_ne!(
        focus_key(&Focus::Normal),
        focus_key(&Focus::Overlay(Overlay::RailOverlay {
            selected: pled_harness_types::AgentId::main(),
        }))
    );
}

#[test]
fn sequential_draw_reconciles_changed_cursor_and_follow_panel() {
    let started_at = Instant::now() - Duration::from_secs(60);
    let mut sequential = regression_state(15, false, started_at);
    let mut sequential_terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    sequential_terminal
        .draw(|frame| {
            prepare_and_draw_frame(frame, &mut sequential);
        })
        .unwrap();
    assert_eq!(sequential.input.input_scroll, 2);
    assert!(sequential.panel.agent_transcript.scroll_from_bottom > 0);

    sequential.input.cursor = 0;
    sequential.focus = Focus::Panel {
        target: crate::state::PanelTarget::Agent(AgentId::main()),
        follow: true,
        follow_paused: false,
    };
    sequential_terminal
        .draw(|frame| {
            prepare_and_draw_frame(frame, &mut sequential);
        })
        .unwrap();

    let mut cold = regression_state(0, true, started_at);
    let mut cold_terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    cold_terminal
        .draw(|frame| {
            prepare_and_draw_frame(frame, &mut cold);
        })
        .unwrap();

    assert_eq!(sequential.input.input_scroll, cold.input.input_scroll);
    assert_eq!(
        sequential.panel.agent_transcript.scroll_from_bottom,
        cold.panel.agent_transcript.scroll_from_bottom
    );
    let sequential_backend = sequential_terminal.backend();
    let cold_backend = cold_terminal.backend();
    assert_eq!(format!("{sequential_backend}"), format!("{cold_backend}"));
}

#[test]
fn window_wants_reconcile_before_read_only_paint() {
    let mut state = AppState::new(Config::default(), "test".into(), 120, 34);
    state.cwd = "/repo".into();
    state
        .files
        .observe_tool_item("read", &serde_json::json!({ "path": "src/main.rs" }), 1);
    state.focus = Focus::Overlay(Overlay::Menu {
        stack: crate::ui::menu::MenuStack::root(crate::ui::menu::MenuId::Files),
        ui: crate::ui::menu::MenuUiState::default(),
    });
    state.last_focus_key = focus_key(&state.focus);
    let area = Rect::new(0, 0, 120, 34);
    let prepared = prepare_frame(area, &mut state, Instant::now());
    let want = state
        .files
        .preview_want
        .clone()
        .expect("files preview reconciled before paint");
    assert_eq!(want.raw, "src/main.rs");
    assert!(
        prepared
            .full_popup
            .as_ref()
            .and_then(|popup| popup.menu.as_ref())
            .is_some_and(|menu| menu.view.id == crate::ui::menu::MenuId::Files)
    );

    let focus = state.focus.clone();
    let overlay_since = state.overlay_since;
    let mut terminal = Terminal::new(TestBackend::new(120, 34)).unwrap();
    terminal
        .draw(|frame| {
            draw(frame, &state, &prepared);
        })
        .unwrap();
    let first = format!("{}", terminal.backend());
    terminal
        .draw(|frame| {
            draw(frame, &state, &prepared);
        })
        .unwrap();

    assert_eq!(state.files.preview_want.as_ref(), Some(&want));
    assert_eq!(state.focus, focus);
    assert_eq!(state.overlay_since, overlay_since);
    assert_eq!(format!("{}", terminal.backend()), first);
}

#[test]
fn completion_window_is_claimed_after_prepare_not_rearmed_by_paint() {
    let mut state = AppState::new(Config::default(), "test".into(), 80, 24);
    state.input.insert_str("!echo @sr");
    let area = Rect::new(0, 0, 80, 24);
    let prepared = prepare_frame(area, &mut state, Instant::now());
    assert_eq!(
        prepared
            .inline_popup
            .as_ref()
            .map(|popup| popup.window)
            .as_ref(),
        Some(&crate::ui::popup::PopupWindow::default())
    );
    let want = state
        .input
        .at_comp
        .claim_want()
        .expect("at-completion window reconciled before paint");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|frame| {
            draw(frame, &state, &prepared);
        })
        .unwrap();

    assert_eq!(state.input.at_comp.claim_want(), None);
    assert_eq!(state.input.bash_comp.claim_want(), None);
    assert_eq!(want.query, "sr");
}

#[test]
fn the_prepared_frame_carries_the_options_the_draw_would_have_built() {
    let mut state = AppState::new(Config::default(), "test".into(), 120, 34);
    let area = Rect::new(0, 0, 120, 34);
    let prepared = prepare_frame(area, &mut state, Instant::now());

    assert_eq!(prepared.opts, state.render_options(area.width));
    assert_eq!(
        prepared.dialog_opts,
        state.render_options(prepared.dialog_area.width)
    );
}

#[test]
fn rail_scroll_reconciles_before_read_only_paint() {
    let mut state = AppState::new(Config::default(), "test".into(), 120, 14);
    // More agents than the 14-row rail lists, the last one selected.
    state.rail.agents = (1..=12)
        .map(|index| finished_agent(&format!("agt_{index}"), index))
        .collect();
    state.focus = Focus::SelectAgent { index: 12 };
    let area = Rect::new(0, 0, 120, 14);
    let prepared = prepare_frame(area, &mut state, Instant::now());
    let rail = prepared.rail.as_ref().expect("rail prepared");
    assert_eq!(rail.selected_subagent, Some(11));
    assert!(rail.agents_scroll > 0);
    assert_eq!(state.rail.agents_scroll, rail.agents_scroll);

    let focus = state.focus.clone();
    let mut terminal = Terminal::new(TestBackend::new(120, 14)).unwrap();
    terminal
        .draw(|frame| {
            draw(frame, &state, &prepared);
        })
        .unwrap();
    let first = format!("{}", terminal.backend());
    terminal
        .draw(|frame| {
            draw(frame, &state, &prepared);
        })
        .unwrap();

    assert_eq!(state.rail.agents_scroll, rail.agents_scroll);
    assert_eq!(state.focus, focus);
    assert_eq!(format!("{}", terminal.backend()), first);
}
