//! The stop ladders: double Esc (redesign §9) and ctrl+c / ctrl+d inside
//! overlays and over a draft (audit #3).

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
use pled_harness_types::model::{Effort, ModelRoute};
use pled_harness_types::state::{AgentKind, AgentStatus};
use pled_harness_types::{AgentId, AgentInfo, Config, Request};

use super::*;
use crate::keys::{Action, handle_key};
use crate::state::{AppState, Focus, Overlay, PanelTarget};

fn esc() -> KeyEvent {
    KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)
}

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

fn agent(id: AgentId, kind: AgentKind, status: AgentStatus) -> AgentInfo {
    AgentInfo {
        id,
        name: "a".into(),
        kind,
        status,
        activity: None,
        started_at_ms: 0,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("p", "m"),
        effort: Effort::High,
        parent: None,
        summary: None,
        error: None,
    }
}

/// A live main turn with a draft in the prompt.
fn turn_state() -> AppState {
    let mut state = AppState::new(Config::default(), "0.1.0".into(), 120, 34);
    state.awaiting_snapshot = false;
    state.rail.upsert_agent(agent(
        AgentId::main(),
        AgentKind::Main,
        AgentStatus::Thinking,
    ));
    state.turn_active = true;
    state.input.insert_str("half a thought");
    state
}

fn with_live_subagent(state: &mut AppState) {
    state.rail.upsert_agent(agent(
        AgentId::new("agt_1"),
        AgentKind::Sub,
        AgentStatus::RunningTool,
    ));
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn esc_peels_layers_before_it_offers_the_stop() {
    let mut state = turn_state();
    let t0 = Instant::now();
    state.focus = Focus::Panel {
        target: PanelTarget::Agent(AgentId::new("agt_1")),
        follow: false,
        follow_paused: false,
    };
    state.panel.target = Some(PanelTarget::Agent(AgentId::new("agt_1")));

    // The first Esc closes the panel and nothing else.
    assert!(handle_key(&mut state, esc(), t0).is_empty());
    assert_eq!(state.focus, Focus::Normal);
    assert_eq!(state.esc_stop, None);

    // A fast second Esc is the first one with nothing left to peel: it only
    // arms the hint — a peel is never half of a stop pair.
    assert!(handle_key(&mut state, esc(), t0 + ms(100)).is_empty());
    assert_eq!(state.esc_stop, Some(EscStop::Armed { at: t0 + ms(100) }));
    assert!(state.turn_active);
}

#[test]
fn double_esc_stops_the_turn_and_keeps_the_draft() {
    let mut state = turn_state();
    let t0 = Instant::now();

    assert!(handle_key(&mut state, esc(), t0).is_empty());
    assert!(hint_armed(&state, t0));
    let actions = handle_key(&mut state, esc(), t0 + ms(499));
    assert_eq!(actions, vec![Action::Send(Request::Interrupt)]);
    assert!(!state.turn_active, "the line stops now, not on TurnEnded");
    assert_eq!(state.input.text, "half a thought");
    // The hint is gone; the escalation window is open but silent.
    assert_eq!(state.esc_stop, Some(EscStop::Stopped { at: t0 + ms(499) }));
    assert!(!hint_armed(&state, t0 + ms(499)));
}

#[test]
fn another_esc_pair_within_two_seconds_stops_all() {
    let mut state = turn_state();
    with_live_subagent(&mut state);
    let t0 = Instant::now();

    handle_key(&mut state, esc(), t0);
    handle_key(&mut state, esc(), t0 + ms(200));
    // 1.9 s after the stop: the pair's first Esc arms "stop all".
    let t1 = t0 + ms(200) + ms(1_900);
    assert!(handle_key(&mut state, esc(), t1).is_empty());
    assert_eq!(state.esc_stop, Some(EscStop::ArmedAll { at: t1 }));
    let actions = handle_key(&mut state, esc(), t1 + ms(300));
    assert_eq!(actions, vec![Action::Send(Request::InterruptAll)]);
    assert_eq!(state.esc_stop, None);
    assert_eq!(state.input.text, "half a thought");
}

#[test]
fn the_windows_lapse_on_their_own_deadline() {
    let mut state = turn_state();
    let t0 = Instant::now();

    handle_key(&mut state, esc(), t0);
    let armed = state.esc_stop.expect("armed");
    // The one-shot wakeup sleeps exactly to here; nothing ticks before or after.
    assert_eq!(armed.deadline(), t0 + ESC_WINDOW);
    assert_eq!(live(&state, t0 + ESC_WINDOW), None);

    // A second Esc after the window is a new first Esc, not a stop.
    let late = t0 + ms(600);
    assert!(handle_key(&mut state, esc(), late).is_empty());
    assert_eq!(state.esc_stop, Some(EscStop::Armed { at: late }));
    assert!(state.turn_active);

    // The escalation window closes after 2 s: an Esc then starts over.
    let stopped_at = late + ms(100);
    handle_key(&mut state, esc(), stopped_at);
    assert_eq!(
        state.esc_stop.map(EscStop::deadline),
        Some(stopped_at + STOP_ALL_WINDOW)
    );
    state.turn_active = true; // a new turn started meanwhile
    let after = stopped_at + STOP_ALL_WINDOW + ms(1);
    assert!(handle_key(&mut state, esc(), after).is_empty());
    assert_eq!(state.esc_stop, Some(EscStop::Armed { at: after }));
}

#[test]
fn an_idle_esc_holds_no_state_so_no_wakeup_is_armed() {
    let mut state = turn_state();
    state.turn_active = false;
    let t0 = Instant::now();
    assert!(handle_key(&mut state, esc(), t0).is_empty());
    assert!(handle_key(&mut state, esc(), t0 + ms(100)).is_empty());
    assert_eq!(state.esc_stop, None);
}

#[test]
fn any_other_key_breaks_the_pair_and_a_held_esc_is_no_double() {
    let mut state = turn_state();
    let t0 = Instant::now();

    handle_key(&mut state, esc(), t0);
    handle_key(
        &mut state,
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE),
        t0 + ms(100),
    );
    assert_eq!(state.esc_stop, None);
    assert!(handle_key(&mut state, esc(), t0 + ms(200)).is_empty());
    assert!(state.turn_active);

    // Bare modifiers (kitty reports them) do not break it.
    let shift = KeyEvent::new(
        KeyCode::Modifier(crossterm::event::ModifierKeyCode::LeftShift),
        KeyModifiers::SHIFT,
    );
    handle_key(&mut state, shift, t0 + ms(250));
    assert!(hint_armed(&state, t0 + ms(250)));

    // Auto-repeat of a held Esc never fires the stop.
    let repeat = KeyEvent {
        code: KeyCode::Esc,
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Repeat,
        state: KeyEventState::NONE,
    };
    assert!(handle_key(&mut state, repeat, t0 + ms(300)).is_empty());
    assert!(state.turn_active);
}

#[test]
fn vim_normal_mode_esc_reaches_the_stop_ladder() {
    let mut state = turn_state();
    state.config.ui.vim = true;
    let t0 = Instant::now();
    // Insert → normal is vim's.
    state.vim.mode = crate::state::VimMode::Insert;
    assert!(handle_key(&mut state, esc(), t0).is_empty());
    assert_eq!(state.vim.mode, crate::state::VimMode::Normal);
    assert_eq!(state.esc_stop, None);
    // In normal mode with nothing pending, the pair stops the turn.
    handle_key(&mut state, esc(), t0 + ms(10));
    let actions = handle_key(&mut state, esc(), t0 + ms(20));
    assert_eq!(actions, vec![Action::Send(Request::Interrupt)]);
}

#[test]
fn ctrl_c_under_the_esc_hint_stops_all_and_keeps_the_draft() {
    let mut state = turn_state();
    let t0 = Instant::now();
    handle_key(&mut state, esc(), t0);
    let actions = handle_key(&mut state, ctrl('c'), t0 + ms(100));
    assert_eq!(actions, vec![Action::Send(Request::InterruptAll)]);
    assert_eq!(state.input.text, "half a thought");
    assert_eq!(state.esc_stop, None);
}

#[test]
fn ctrl_c_in_an_overlay_closes_it_and_nothing_else() {
    let overlays = [
        Overlay::EffortPicker { index: 0 },
        Overlay::ModePicker { index: 0 },
        Overlay::RailOverlay {
            selected: AgentId::main(),
        },
        Overlay::Settings {
            ui: Default::default(),
        },
    ];
    for overlay in overlays {
        let mut state = turn_state();
        with_live_subagent(&mut state);
        state.focus = Focus::Overlay(overlay.clone());
        let t0 = Instant::now();
        // Twice: neither press interrupts, clears the draft or quits.
        for t in [t0, t0 + ms(300)] {
            assert!(
                handle_key(&mut state, ctrl('c'), t).is_empty(),
                "{overlay:?}"
            );
        }
        assert_eq!(state.focus, Focus::Normal, "{overlay:?}");
        assert!(state.turn_active, "{overlay:?}");
        assert_eq!(
            state.input.text, "",
            "{overlay:?}: second press is the prompt's"
        );
        assert!(!state.quit);
    }
}

#[test]
fn ctrl_c_in_the_theme_picker_rolls_the_preview_back() {
    let mut state = turn_state();
    let original = state.theme.clone();
    let name = state.config.theme.name.clone();
    state.focus = Focus::Overlay(Overlay::ThemePicker {
        index: 1,
        original_theme: Box::new(original.clone()),
        original_name: name.clone(),
        step: crate::state::ThemePickerStep::SelectTheme,
        user_themes: Vec::new(),
    });
    state.theme = pled_harness_render::Theme::mono();
    state.config.theme.name = "previewed".into();

    assert!(handle_key(&mut state, ctrl('c'), Instant::now()).is_empty());
    assert_eq!(state.focus, Focus::Normal);
    assert_eq!(state.theme, original);
    assert_eq!(state.config.theme.name, name);
    assert_eq!(state.input.text, "half a thought");
}

#[test]
fn ctrl_d_quits_only_from_an_empty_prompt() {
    let mut state = turn_state();
    state.turn_active = false;
    state.input.cursor = 0;
    let actions = handle_key(&mut state, ctrl('d'), Instant::now());
    assert!(actions.is_empty());
    assert!(!state.quit);
    // Readline: it deletes forward instead.
    assert_eq!(state.input.text, "alf a thought");

    state.input.text.clear();
    state.input.cursor = 0;
    assert_eq!(
        handle_key(&mut state, ctrl('d'), Instant::now()),
        vec![Action::Quit]
    );
    assert!(state.quit);
}
