//! The Fusion entry in the model picker: its strip picks both halves, applies
//! the pair, and turns Fusion off.

use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::buffer::Buffer;

use pled_harness_types::{
    Config, FusionChoice, FusionPick, ModelInfo, ModelKind, ModelRoute, ModelTier, Request,
    SessionId, SessionMeta,
};

use crate::keys::{Action, handle_key};
use crate::state::{AppState, Focus, Overlay};
use crate::ui::model_palette::{ModelPalette, Row, Sources};

fn model(id: &str, name: &str, tier: Option<ModelTier>, iq: f32) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new("devin", id),
        display_name: name.to_string(),
        context_window: Some(200_000),
        kind: ModelKind::Chat,
        tier,
        intelligence: Some(iq),
        ..Default::default()
    }
}

fn route(id: &str) -> ModelRoute {
    ModelRoute::new("devin", id)
}

/// On `devin/gpt`, Fusion off unless `fusion` says otherwise.
fn state(fusion: Option<FusionPick>) -> (AppState, tempfile::TempDir) {
    let mut state = AppState::new(Config::default(), "test".into(), 120, 34);
    let dir = tempfile::tempdir().expect("tempdir");
    state.paths = pled_harness_config::Paths::under(dir.path());
    state.model_flags.clear();
    state.recent_models.clear();
    state.awaiting_snapshot = false;
    let mut meta = SessionMeta::new(
        SessionId::new("ses_fusion"),
        std::path::PathBuf::from("/tmp"),
        route("gpt"),
    );
    meta.fusion = fusion;
    state.meta = Some(meta);
    state.models = vec![
        model("fusion", "Fusion", None, 0.0),
        model("gpt", "GPT-5", Some(ModelTier::Frontier), 90.0),
        model("opus", "Opus 5", Some(ModelTier::Frontier), 80.0),
        model("swe", "SWE 1.5", Some(ModelTier::Standard), 70.0),
        model("haiku", "Haiku", Some(ModelTier::Flash), 40.0),
    ];
    (state, dir)
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn press(state: &mut AppState, code: KeyCode) -> Vec<Action> {
    handle_key(state, key(code), Instant::now())
}

fn palette(state: &AppState) -> &ModelPalette {
    match &state.focus {
        Focus::Overlay(Overlay::ModelPalette { palette }) => palette,
        other => panic!("expected the model palette, got {other:?}"),
    }
}

/// `/model`, the search narrowed to the Fusion row, Enter: the strip is open.
fn open_fusion_strip(state: &mut AppState) {
    crate::commands::execute(state, "/model");
    for c in "fusion".chars() {
        press(state, KeyCode::Char(c));
    }
    let src = Sources::of(state);
    let rows = palette(state).rows(&src);
    let on = palette(state)
        .selected(&rows)
        .and_then(Row::model)
        .map(|m| m.route.clone());
    assert_eq!(on, Some(route("fusion")));
    assert!(press(state, KeyCode::Enter).is_empty());
    assert!(
        palette(state)
            .strip
            .as_ref()
            .is_some_and(|s| s.fusion.is_some())
    );
}

fn render(state: &mut AppState) -> Buffer {
    state.last_focus_key = crate::ui::focus_key(&state.focus);
    let mut terminal =
        ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 34)).expect("terminal");
    terminal
        .draw(|frame| {
            let prepared = crate::ui::prepare_frame(frame.area(), state, Instant::now());
            crate::ui::draw(frame, state, &prepared);
        })
        .expect("draw");
    terminal.backend().buffer().clone()
}

fn screen(buffer: &Buffer) -> String {
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_strip_applies_the_default_lead_and_leaves_the_sidekick_to_the_daemon() {
    let (mut state, _dir) = state(None);
    open_fusion_strip(&mut state);
    let actions = press(&mut state, KeyCode::Enter);
    let [
        Action::Send(Request::SetFusion {
            fusion: Some(choice),
        }),
    ] = actions.as_slice()
    else {
        panic!("expected one SetFusion, got {actions:?}");
    };
    assert_eq!(choice.lead, Some(route("gpt")));
    assert_eq!(choice.sidekick, None);
    assert!(matches!(state.focus, Focus::Normal), "the picker closes");
}

#[test]
fn arrows_pick_each_half_and_tab_switches_between_them() {
    let (mut state, _dir) = state(None);
    open_fusion_strip(&mut state);
    // Right moves the lead from GPT to Opus and the sidekick from Auto to GPT.
    press(&mut state, KeyCode::Right);
    press(&mut state, KeyCode::Tab);
    press(&mut state, KeyCode::Right);
    let actions = press(&mut state, KeyCode::Enter);
    let [
        Action::Send(Request::SetFusion {
            fusion: Some(FusionChoice { lead, sidekick, .. }),
        }),
    ] = actions.as_slice()
    else {
        panic!("expected one SetFusion, got {actions:?}");
    };
    assert_eq!(lead.as_ref(), Some(&route("opus")));
    assert_eq!(sidekick.as_ref(), Some(&route("gpt")));
}

#[test]
fn esc_keeps_everything_and_leaves_the_picker_open() {
    let (mut state, _dir) = state(None);
    open_fusion_strip(&mut state);
    press(&mut state, KeyCode::Right);
    assert!(press(&mut state, KeyCode::Esc).is_empty());
    assert!(palette(&state).strip.is_none());
}

#[test]
fn backspace_turns_fusion_off_only_while_it_is_on() {
    let (mut off, _dir) = state(None);
    open_fusion_strip(&mut off);
    assert!(press(&mut off, KeyCode::Backspace).is_empty());
    assert!(
        palette(&off).strip.is_some(),
        "nothing to turn off, strip stays"
    );

    let (mut on, _dir) = state(Some(FusionPick {
        lead: route("gpt"),
        sidekick: route("swe"),
    }));
    open_fusion_strip(&mut on);
    let actions = press(&mut on, KeyCode::Backspace);
    assert_eq!(
        actions,
        vec![Action::Send(Request::SetFusion { fusion: None })]
    );
    assert!(matches!(on.focus, Focus::Normal));
}

#[test]
fn the_strip_starts_on_the_running_pair() {
    let (mut state, _dir) = state(Some(FusionPick {
        lead: route("opus"),
        sidekick: route("haiku"),
    }));
    open_fusion_strip(&mut state);
    // The pair the session runs is already what Enter would ask for: no request.
    assert!(press(&mut state, KeyCode::Enter).is_empty());
}

#[test]
fn the_fusion_entry_fills_no_config_role() {
    let (mut state, _dir) = state(None);
    crate::commands::execute(&mut state, "/model");
    for c in "fusion".chars() {
        press(&mut state, KeyCode::Char(c));
    }
    if let Focus::Overlay(Overlay::ModelPalette { palette }) = &mut state.focus {
        palette.assigning = Some(crate::ui::model_palette_roles::Role::Default);
    }
    assert!(press(&mut state, KeyCode::Enter).is_empty());
    assert!(palette(&state).strip.is_none());
    assert!(state.config.provider.default.is_none());
}

#[test]
fn the_strip_draws_both_halves_and_the_off_key_only_while_on() {
    let (mut state, _dir) = state(None);
    open_fusion_strip(&mut state);
    let shown = screen(&render(&mut state));
    assert!(shown.contains("lead") && shown.contains("GPT-5"), "{shown}");
    assert!(
        shown
            .lines()
            .any(|line| line.contains("sidekick") && line.contains("Auto")),
        "{shown}"
    );
    assert!(!shown.contains("off"), "{shown}");

    let (mut on, _dir) = state_on();
    open_fusion_strip(&mut on);
    let shown = screen(&render(&mut on));
    assert!(
        shown
            .lines()
            .any(|line| line.contains("sidekick") && line.contains("SWE 1.5")),
        "{shown}"
    );
    assert!(shown.contains("off"), "{shown}");
}

fn state_on() -> (AppState, tempfile::TempDir) {
    state(Some(FusionPick {
        lead: route("gpt"),
        sidekick: route("swe"),
    }))
}
