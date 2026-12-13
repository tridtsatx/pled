use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use pled_harness_types::{
    AuthState, Config, Effort, ModelFlags, ModelInfo, ModelKind, ModelRoute, ProviderAuthInfo,
    Request, SessionId, SessionMeta,
};

use crate::keys::{Action, handle_key};
use crate::state::{AppState, Focus, Overlay};
use crate::ui::model_catalog::Capability;
use crate::ui::model_palette::{ModelPalette, Pane, Row, Scope, Sources, StripRow};
use crate::ui::model_palette_roles::Role;

fn model(provider: &str, id: &str, efforts: Option<&[Effort]>) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, id),
        display_name: id.to_string(),
        context_window: Some(200_000),
        supports_reasoning: true,
        supports_vision: false,
        supported_efforts: efforts.map(<[Effort]>::to_vec),
        pricing: None,
        ..Default::default()
    }
}

fn meta(route: &str, effort: Effort, zdr: bool) -> SessionMeta {
    let (provider, id) = route.split_once('/').unwrap_or(("p", route));
    SessionMeta {
        effort,
        mode: pled_harness_types::Mode::Build,
        zdr,
        ..SessionMeta::new(
            SessionId::new("ses_palette"),
            std::path::PathBuf::from("/tmp"),
            ModelRoute::new(provider, id),
        )
    }
}

/// A state on `p/a` at `high`, prefs and config in a temp dir (the marks and
/// the roles write them) and no recents leaking in from the real `prefs.toml`.
fn state() -> (AppState, tempfile::TempDir) {
    let mut state = AppState::new(Config::default(), "test".into(), 120, 34);
    let dir = tempfile::tempdir().expect("tempdir");
    state.paths = pled_harness_config::Paths::under(dir.path());
    state.model_flags.clear();
    state.recent_models.clear();
    state.awaiting_snapshot = false;
    state.meta = Some(meta("p/a", Effort::High, false));
    state.models = vec![
        model("p", "a", None),
        model("p", "b", Some(&[Effort::Low, Effort::Medium])),
        model("p", "haiku", None),
    ];
    (state, dir)
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn alt(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::ALT)
}

fn press(state: &mut AppState, event: KeyEvent) -> Vec<Action> {
    handle_key(state, event, Instant::now())
}

fn typed(state: &mut AppState, text: &str) {
    for c in text.chars() {
        press(state, key(KeyCode::Char(c)));
    }
}

fn palette(state: &AppState) -> &ModelPalette {
    match &state.focus {
        Focus::Overlay(Overlay::ModelPalette { palette }) => palette,
        other => panic!("expected the model palette, got {other:?}"),
    }
}

fn open(state: &mut AppState) {
    let actions = crate::commands::execute(state, "/model");
    assert_eq!(
        actions,
        vec![
            Action::Send(Request::ListModels),
            Action::Send(Request::ListAuth)
        ]
    );
    palette(state);
}

fn sequence(actions: &[Action]) -> Vec<Request> {
    match actions {
        [Action::Send(request)] => vec![request.clone()],
        [Action::SendSequence { requests }] => requests.clone(),
        other => panic!("expected one send, got {other:?}"),
    }
}

/// The highlighted model's route.
fn highlighted(state: &AppState) -> Option<String> {
    let src = Sources::of(state);
    let rows = palette(state).rows(&src);
    palette(state)
        .selected(&rows)
        .and_then(Row::model)
        .map(|m| m.route.to_string())
}

/// Enter opens the strip, Enter applies it.
fn use_highlighted(state: &mut AppState) -> Vec<Action> {
    assert!(
        press(state, key(KeyCode::Enter)).is_empty(),
        "the strip opens"
    );
    assert!(palette(state).strip.is_some());
    press(state, key(KeyCode::Enter))
}

/// Navigation, typing, focus moves, kind tabs and Esc send nothing at all.
#[test]
fn only_enter_reaches_the_daemon() {
    let (mut state, _dir) = state();
    open(&mut state);
    for event in [
        key(KeyCode::Down),
        key(KeyCode::Up),
        key(KeyCode::Char('x')),
        key(KeyCode::Backspace),
        key(KeyCode::Tab),
        key(KeyCode::BackTab),
        key(KeyCode::Left),
        key(KeyCode::Down),
        key(KeyCode::Up),
        key(KeyCode::Right),
        key(KeyCode::PageDown),
        alt(KeyCode::Right),
        alt(KeyCode::Left),
        KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL),
        key(KeyCode::Esc),
    ] {
        assert!(press(&mut state, event).is_empty(), "{event:?} sent");
    }
    assert_eq!(state.focus, Focus::Normal, "esc closes");
}

/// The picker's own chord (alt+p) toggles it: pressed inside, it closes.
#[test]
fn the_picker_chord_closes_the_picker() {
    let (mut state, _dir) = state();
    let alt_p = KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT);
    press(&mut state, alt_p);
    palette(&state);
    assert!(press(&mut state, alt_p).is_empty());
    assert_eq!(state.focus, Focus::Normal);

    // Rebound to a bare letter, the key types into the search instead.
    let (mut state, _dir) = self::state();
    open(&mut state);
    state.keymap.set_binding(
        crate::binding::Action::ModelPicker,
        crate::binding::parse_binding("m").expect("binding"),
    );
    press(&mut state, key(KeyCode::Char('m')));
    assert_eq!(palette(&state).query, "m");
}

/// Every letter is search text, `h j k l` included; Enter, Enter uses it.
#[test]
fn letters_type_into_the_search() {
    let (mut state, _dir) = state();
    open(&mut state);
    typed(&mut state, "haiku");
    assert_eq!(palette(&state).query, "haiku");
    assert!(state.model_flags.is_empty(), "plain letters never mark");
    assert_eq!(
        sequence(&use_highlighted(&mut state)),
        vec![Request::SetModel(ModelRoute::new("p", "haiku"))]
    );
    assert_eq!(state.focus, Focus::Normal);
}

/// ←/→ move the focus between the sidebar and the list; Tab toggles it; only
/// moving in the sidebar changes the scope.
#[test]
fn arrows_move_the_focus_and_tab_never_changes_the_scope() {
    let (mut state, _dir) = state();
    open(&mut state);
    assert_eq!(palette(&state).pane, Pane::List);
    press(&mut state, key(KeyCode::Left));
    assert_eq!(palette(&state).pane, Pane::Sidebar);
    for _ in 0..5 {
        press(&mut state, key(KeyCode::Tab));
        assert_eq!(palette(&state).scope, Scope::All, "tab is no scope key");
    }
    assert_eq!(palette(&state).pane, Pane::List);
    press(&mut state, key(KeyCode::BackTab));
    assert_eq!(palette(&state).pane, Pane::Sidebar);
    // In the sidebar ↑/↓ walk the scopes, clamped at the top.
    press(&mut state, key(KeyCode::Down));
    assert_eq!(palette(&state).scope, Scope::Favourites);
    press(&mut state, key(KeyCode::Down));
    assert_eq!(palette(&state).scope, Scope::Provider("p".to_string()));
    for _ in 0..5 {
        press(&mut state, key(KeyCode::Up));
    }
    assert_eq!(palette(&state).scope, Scope::Roles);
    press(&mut state, key(KeyCode::Down));
    press(&mut state, key(KeyCode::Right));
    assert_eq!(palette(&state).pane, Pane::List);
    assert_eq!(palette(&state).scope, Scope::All);
    // In the list they move the model.
    press(&mut state, key(KeyCode::Down));
    assert_eq!(highlighted(&state).as_deref(), Some("p/b"));
    // Enter in the sidebar hands the focus back to the list.
    press(&mut state, key(KeyCode::Left));
    assert!(press(&mut state, key(KeyCode::Enter)).is_empty());
    assert_eq!(palette(&state).pane, Pane::List);
}

/// Typing in the sidebar searches the models, from the list.
#[test]
fn typing_from_the_sidebar_searches() {
    let (mut state, _dir) = state();
    open(&mut state);
    press(&mut state, key(KeyCode::Left));
    press(&mut state, key(KeyCode::Up));
    assert_eq!(palette(&state).scope, Scope::Roles);
    press(&mut state, key(KeyCode::Char('h')));
    assert_eq!(palette(&state).pane, Pane::List);
    assert_eq!(palette(&state).scope, Scope::All, "Roles lists no models");
    assert_eq!(highlighted(&state).as_deref(), Some("p/haiku"));
}

/// Alt+←/→ walk the kind tabs and wrap; F5 and ctrl+r refresh; alt+k is
/// the capability filter.
#[test]
fn kind_tabs_refresh_and_capability_keys() {
    let (mut state, _dir) = state();
    open(&mut state);
    assert_eq!(palette(&state).kind, None, "all, as omp opens");
    press(&mut state, alt(KeyCode::Right));
    assert_eq!(palette(&state).kind, Some(ModelKind::Chat));
    press(&mut state, alt(KeyCode::Left));
    press(&mut state, alt(KeyCode::Left));
    assert_eq!(palette(&state).kind, Some(ModelKind::Other), "wraps");
    for event in [
        key(KeyCode::F(5)),
        KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL),
    ] {
        assert_eq!(
            press(&mut state, event),
            vec![Action::Send(Request::RefreshModels)]
        );
    }
    press(&mut state, alt(KeyCode::Char('k')));
    assert_eq!(palette(&state).capability, Capability::Reasoning);
}

/// Enter opens the strip on the session; ↓ reaches the thinking row, →
/// walks the model's own ladder, Enter sends route then effort, in order.
#[test]
fn the_strip_sends_the_route_then_the_changed_effort() {
    let (mut state, _dir) = state();
    open(&mut state);
    press(&mut state, key(KeyCode::Down));
    assert!(press(&mut state, key(KeyCode::Enter)).is_empty());
    let strip = palette(&state).strip.clone().expect("strip");
    assert_eq!(strip.role(), Role::Session);
    // `high` snapped onto `b`'s low/medium.
    assert_eq!(strip.effort, Some(Effort::Medium));
    press(&mut state, key(KeyCode::Down));
    assert_eq!(
        palette(&state).strip.as_ref().map(|s| s.row),
        Some(StripRow::Thinking)
    );
    assert!(press(&mut state, key(KeyCode::Right)).is_empty());
    assert_eq!(
        palette(&state).strip.as_ref().and_then(|s| s.effort),
        Some(Effort::Low),
        "past medium the ladder wraps to low"
    );
    let actions = press(&mut state, key(KeyCode::Enter));
    assert_eq!(
        sequence(&actions),
        vec![
            Request::SetModel(ModelRoute::new("p", "b")),
            Request::SetEffort {
                effort: Effort::Low
            },
        ]
    );
    assert_eq!(state.focus, Focus::Normal);
}

/// Esc in the strip keeps everything as it was, the picker open.
#[test]
fn esc_in_the_strip_keeps() {
    let (mut state, _dir) = state();
    open(&mut state);
    press(&mut state, key(KeyCode::Enter));
    press(&mut state, key(KeyCode::Right));
    press(&mut state, key(KeyCode::Right));
    assert!(press(&mut state, key(KeyCode::Esc)).is_empty());
    assert!(palette(&state).strip.is_none());
    assert_eq!(state.config.context.compaction_model, None);
    assert_eq!(highlighted(&state).as_deref(), Some("p/a"));
}

/// A config role from the strip is written like /settings writes it, the
/// picker stays; the same role again clears it.
#[test]
fn the_strip_assigns_and_clears_a_config_role() {
    let (mut state, _dir) = state();
    open(&mut state);
    press(&mut state, key(KeyCode::Down));
    press(&mut state, key(KeyCode::Enter));
    let roles = palette(&state).strip.as_ref().map(|s| s.roles.clone());
    assert_eq!(
        roles,
        Some(vec![
            Role::Session,
            Role::Default,
            Role::Compaction,
            Role::Title,
            Role::Explain
        ]),
        "no fusion halves while fusion is off"
    );
    press(&mut state, key(KeyCode::Right));
    press(&mut state, key(KeyCode::Right));
    assert!(press(&mut state, key(KeyCode::Enter)).is_empty());
    assert_eq!(
        state.config.context.compaction_model.as_deref(),
        Some("p/b")
    );
    assert!(palette(&state).strip.is_none(), "the picker stays open");
    press(&mut state, key(KeyCode::Enter));
    press(&mut state, key(KeyCode::Right));
    press(&mut state, key(KeyCode::Right));
    press(&mut state, key(KeyCode::Enter));
    assert_eq!(state.config.context.compaction_model, None);
}

/// The fusion halves are offered once a pair is set; assigning one keeps the
/// other.
#[test]
fn fusion_halves_replace_one_side_of_the_pair() {
    let (mut state, _dir) = state();
    state.config.ui.fusion = Some(pled_harness_types::config::FusionConfig {
        planner: "p/a".to_string(),
        implementer: "p/b".to_string(),
    });
    open(&mut state);
    typed(&mut state, "haiku");
    press(&mut state, key(KeyCode::Enter));
    let implementer = palette(&state)
        .strip
        .as_ref()
        .and_then(|s| s.roles.iter().position(|r| *r == Role::Implementer))
        .expect("offered");
    for _ in 0..implementer {
        press(&mut state, key(KeyCode::Right));
    }
    press(&mut state, key(KeyCode::Enter));
    let fusion = state.config.ui.fusion.clone().expect("still on");
    assert_eq!(
        (fusion.planner.as_str(), fusion.implementer.as_str()),
        ("p/a", "p/haiku")
    );
}

/// The Roles view: Enter picks a model for a role, Esc cancels, ⌫ clears.
#[test]
fn the_roles_view_assigns_and_clears() {
    let (mut state, _dir) = state();
    open(&mut state);
    press(&mut state, key(KeyCode::Left));
    press(&mut state, key(KeyCode::Up));
    press(&mut state, key(KeyCode::Enter));
    assert_eq!(palette(&state).scope, Scope::Roles);
    assert_eq!(palette(&state).pane, Pane::List);
    press(&mut state, key(KeyCode::Down));
    press(&mut state, key(KeyCode::Down));
    assert_eq!(palette(&state).selected_role(), Role::Compaction);

    // Esc out of an assignment lands back on Roles.
    press(&mut state, key(KeyCode::Enter));
    assert_eq!(palette(&state).assigning, Some(Role::Compaction));
    assert_eq!(palette(&state).scope, Scope::All);
    press(&mut state, key(KeyCode::Esc));
    assert_eq!(palette(&state).assigning, None);
    assert_eq!(palette(&state).scope, Scope::Roles);

    press(&mut state, key(KeyCode::Enter));
    typed(&mut state, "haiku");
    assert!(press(&mut state, key(KeyCode::Enter)).is_empty());
    assert_eq!(
        state.config.context.compaction_model.as_deref(),
        Some("p/haiku")
    );
    assert_eq!(palette(&state).scope, Scope::Roles);
    assert_eq!(palette(&state).query, "", "the search went with it");

    press(&mut state, key(KeyCode::Backspace));
    assert_eq!(state.config.context.compaction_model, None);
}

/// The session role from the Roles view: the strip opens on its thinking row.
#[test]
fn the_session_role_goes_through_the_thinking_row() {
    let (mut state, _dir) = state();
    open(&mut state);
    press(&mut state, key(KeyCode::Left));
    press(&mut state, key(KeyCode::Up));
    press(&mut state, key(KeyCode::Right));
    press(&mut state, key(KeyCode::Enter));
    assert_eq!(palette(&state).assigning, Some(Role::Session));
    // The selection waits on the model that holds the role.
    assert_eq!(highlighted(&state).as_deref(), Some("p/a"));
    press(&mut state, key(KeyCode::Down));
    press(&mut state, key(KeyCode::Enter));
    assert_eq!(
        palette(&state).strip.as_ref().map(|s| s.row),
        Some(StripRow::Thinking)
    );
    assert_eq!(
        sequence(&press(&mut state, key(KeyCode::Enter))),
        vec![
            Request::SetModel(ModelRoute::new("p", "b")),
            Request::SetEffort {
                effort: Effort::Medium
            },
        ]
    );
}

/// A fusion half while fusion is off: said, not guessed.
#[test]
fn a_fusion_role_without_fusion_is_refused() {
    let (mut state, _dir) = state();
    open(&mut state);
    press(&mut state, key(KeyCode::Left));
    press(&mut state, key(KeyCode::Up));
    press(&mut state, key(KeyCode::Right));
    for _ in 0..5 {
        press(&mut state, key(KeyCode::Down));
    }
    assert_eq!(palette(&state).selected_role(), Role::Planner);
    press(&mut state, key(KeyCode::Enter));
    assert_eq!(palette(&state).assigning, None);
    assert!(notices(&state).iter().any(|n| n.contains("fusion is off")));
}

/// Typing onto a narrower model snaps the effort the strip sends.
#[test]
fn typing_onto_a_narrower_model_snaps_the_effort() {
    let (mut state, _dir) = state();
    state.meta = Some(meta("p/a", Effort::Max, false));
    open(&mut state);
    press(&mut state, key(KeyCode::Char('b')));
    assert_eq!(
        sequence(&use_highlighted(&mut state)),
        vec![
            Request::SetModel(ModelRoute::new("p", "b")),
            Request::SetEffort {
                effort: Effort::Medium
            },
        ]
    );
}

#[test]
fn using_the_current_route_and_effort_sends_nothing() {
    let (mut state, _dir) = state();
    open(&mut state);
    assert!(use_highlighted(&mut state).is_empty());
    assert_eq!(state.focus, Focus::Normal);
}

/// With ZDR on, the palette offers only capable routes.
#[test]
fn zdr_on_filters_the_palette() {
    let (mut state, _dir) = state();
    state.meta = Some(meta("p/a", Effort::High, true));
    state.model_flags.insert(
        "p/a".to_string(),
        ModelFlags {
            zdr_capable: true,
            favorite: false,
        },
    );
    open(&mut state);
    assert!(Sources::of(&state).zdr_only);
    press(&mut state, key(KeyCode::Down));
    // Only `p/a` is listed, so Down stays there and using it is a no-op.
    assert!(use_highlighted(&mut state).is_empty());
}

#[test]
fn the_open_palette_tracks_privacy_and_catalog_changes() {
    let (mut state, _dir) = state();
    for (model, policy) in state.models.iter_mut().zip([Some(true), Some(false), None]) {
        model.privacy.zdr = policy;
    }
    state.model_flags = state
        .models
        .iter()
        .map(|model| {
            (
                model.route.to_string(),
                ModelFlags {
                    zdr_capable: true,
                    favorite: false,
                },
            )
        })
        .collect();
    let listed = |state: &AppState| -> Vec<String> {
        palette(state)
            .rows(&Sources::of(state))
            .iter()
            .filter_map(Row::model)
            .map(|model| model.route.model.clone())
            .collect()
    };
    open(&mut state);
    assert_eq!(listed(&state), ["a", "b", "haiku"]);

    state.meta.as_mut().unwrap().zdr = true;
    assert_eq!(
        listed(&state),
        ["a", "haiku"],
        "a flag cannot override a denial"
    );
    state.config.privacy.zdr_only = true;
    assert_eq!(
        listed(&state),
        ["a"],
        "global privacy rejects marked unknowns"
    );

    state.models[2].privacy.zdr = Some(true);
    assert_eq!(
        listed(&state),
        ["a", "haiku"],
        "refreshed effective privacy is live"
    );
    state.config.privacy.zdr_only = false;
    state.config.zdr = pled_harness_types::ZdrMode::Off;
    assert_eq!(
        listed(&state),
        ["a", "b", "haiku"],
        "Off ignores a stale session bit"
    );
}

#[test]
fn enabling_zdr_uses_effective_policy_before_user_trust() {
    for (policy, marked, strict, enables) in [
        (Some(true), false, false, true),
        (Some(false), true, false, false),
        (None, true, false, true),
        (None, false, false, false),
        (None, true, true, false),
        (Some(true), false, true, true),
    ] {
        let (mut state, _dir) = state();
        state.models[0].privacy.zdr = policy;
        state.config.privacy.zdr_only = strict;
        state.model_flags.insert(
            "p/a".into(),
            ModelFlags {
                zdr_capable: marked,
                favorite: false,
            },
        );
        let actions = press(&mut state, alt(KeyCode::Char('z')));
        if enables {
            assert_eq!(actions, [Action::Send(Request::SetZdr { enabled: true })]);
        } else {
            assert!(palette(&state).for_zdr);
            assert!(
                !palette(&state)
                    .rows(&Sources::of(&state))
                    .iter()
                    .filter_map(Row::model)
                    .any(|model| model.route.model == "a")
            );
        }
    }
}

#[test]
fn a_catalog_confirmed_active_model_keeps_its_mark_while_zdr_is_on() {
    let (mut state, _dir) = state();
    state.meta.as_mut().unwrap().zdr = true;
    state.models[0].privacy.zdr = Some(true);
    state.model_flags.insert(
        "p/a".into(),
        ModelFlags {
            zdr_capable: true,
            favorite: true,
        },
    );
    open(&mut state);
    assert!(press(&mut state, alt(KeyCode::Char('z'))).is_empty());
    assert!(
        state
            .model_flags
            .get("p/a")
            .is_some_and(|flags| flags.zdr_capable)
    );
}

#[test]
fn a_strip_open_before_strict_privacy_cannot_apply_a_marked_unknown() {
    let (mut state, _dir) = state();
    state.model_flags.insert(
        "p/b".into(),
        ModelFlags {
            zdr_capable: true,
            favorite: false,
        },
    );
    open(&mut state);
    typed(&mut state, "b");
    press(&mut state, key(KeyCode::Enter));
    assert!(palette(&state).strip.is_some());
    state.config.privacy.zdr_only = true;
    assert!(press(&mut state, key(KeyCode::Enter)).is_empty());
    assert!(palette(&state).strip.is_none());
}

#[test]
fn the_detail_zdr_badge_does_not_override_denied_or_strict_unknown_policy() {
    for (policy, strict, badge) in [
        (Some(false), false, false),
        (None, true, false),
        (None, false, true),
        (Some(true), true, true),
    ] {
        let (mut state, _dir) = state();
        state.models.truncate(1);
        state.models[0].privacy.zdr = policy;
        state.model_flags.insert(
            "p/a".into(),
            ModelFlags {
                zdr_capable: true,
                favorite: false,
            },
        );
        open(&mut state);
        press(&mut state, key(KeyCode::Enter));
        state.config.privacy.zdr_only = strict;
        let view = draw(&mut state, 150, 42);
        let badge_shown = view
            .lines()
            .any(|line| line.contains("current") && line.contains("zdr"));
        assert_eq!(badge_shown, badge, "{view}");
    }
}

/// Alt+Z on a route that is not capable: the palette picks a capable one and
/// the session switch sends route then ZDR in one ordered sequence.
#[test]
fn the_zdr_flow_switches_then_enables_in_order() {
    let (mut state, _dir) = state();
    state.model_flags.insert(
        "p/b".to_string(),
        ModelFlags {
            zdr_capable: true,
            favorite: false,
        },
    );
    press(&mut state, alt(KeyCode::Char('z')));
    assert!(palette(&state).for_zdr);
    assert_eq!(
        sequence(&use_highlighted(&mut state)),
        vec![
            Request::SetModel(ModelRoute::new("p", "b")),
            Request::SetEffort {
                effort: Effort::Medium
            },
            Request::SetZdr { enabled: true },
        ]
    );
    assert!(
        state.meta.as_ref().is_some_and(|m| !m.zdr),
        "ZDR shows on once the daemon says so"
    );
}

#[test]
fn mark_chords_toggle_flags_and_follow_rebinds() {
    let (mut state, _dir) = state();
    open(&mut state);
    let actions = press(&mut state, alt(KeyCode::Char('z')));
    assert!(matches!(
        actions.as_slice(),
        [Action::Send(Request::SetModelFlag { model, flags })]
            if model == "p/a" && flags.zdr_capable
    ));
    let ctrl_g = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL);
    press(&mut state, ctrl_g);
    assert!(state.model_flags.get("p/a").is_some_and(|f| f.favorite));
    assert!(palette(&state).query.is_empty(), "chords never type");

    state.keymap.set_bindings(
        crate::binding::Action::ModelPickerFavorite,
        vec![crate::binding::Binding {
            code: KeyCode::Char('m'),
            mods: KeyModifiers::CONTROL,
        }],
    );
    assert!(press(&mut state, ctrl_g).is_empty(), "old chord goes quiet");
    press(
        &mut state,
        KeyEvent::new(KeyCode::Char('m'), KeyModifiers::CONTROL),
    );
    assert!(state.model_flags.get("p/a").is_some_and(|f| !f.favorite));
}

#[test]
fn the_active_route_keeps_its_zdr_mark_while_zdr_is_on() {
    let (mut state, _dir) = state();
    state.meta = Some(meta("p/a", Effort::High, true));
    state.model_flags.insert(
        "p/a".to_string(),
        ModelFlags {
            zdr_capable: true,
            favorite: false,
        },
    );
    open(&mut state);
    assert!(press(&mut state, alt(KeyCode::Char('z'))).is_empty());
    assert!(state.model_flags.get("p/a").is_some_and(|f| f.zdr_capable));
}

fn provider(id: &str, state: AuthState, accounts: &[&str]) -> ProviderAuthInfo {
    ProviderAuthInfo {
        id: id.to_string(),
        display_name: id.to_string(),
        auth_kind: "oauth".to_string(),
        detail: String::new(),
        recommended: false,
        state,
        accounts: accounts.iter().map(|a| a.to_string()).collect(),
        active: accounts.first().map(|a| a.to_string()),
    }
}

/// `/login` lands on the first provider to sign in to, in the sidebar;
/// Enter starts the flow inline and the palette stays open to show it; when
/// it finishes the list follows the provider's new models.
#[test]
fn login_lands_on_the_first_sign_in_and_follows_it() {
    let (mut state, _dir) = state();
    state.auth_providers = vec![
        provider("p", AuthState::Configured, &["one"]),
        provider("zed", AuthState::NotConfigured, &[]),
    ];
    crate::commands::execute(&mut state, "/login");
    assert_eq!(palette(&state).pane, Pane::Sidebar);
    let actions = press(&mut state, key(KeyCode::Enter));
    assert_eq!(
        actions,
        vec![Action::Send(Request::Login {
            provider: "zed".to_string()
        })]
    );
    assert_eq!(palette(&state).scope, Scope::Provider("zed".to_string()));
    assert_eq!(
        palette(&state).login.as_ref().map(|l| l.provider.as_str()),
        Some("zed")
    );

    let now = Instant::now();
    state.apply_login_progress(
        "zed".to_string(),
        pled_harness_types::LoginStage::Waiting,
        now,
    );
    assert!(
        palette(&state)
            .login
            .as_ref()
            .is_some_and(|l| l.text.contains("waiting") && !l.failed)
    );
    state.apply_login_progress(
        "zed".to_string(),
        pled_harness_types::LoginStage::Done {
            label: "me".to_string(),
        },
        now,
    );
    assert_eq!(palette(&state).login, None);
    assert_eq!(palette(&state).pane, Pane::List);
    state.auth_providers = vec![provider("zed", AuthState::Configured, &["me"])];
    state.models.push(model("zed", "zeta", None));
    assert_eq!(
        sequence(&use_highlighted(&mut state)),
        vec![Request::SetModel(ModelRoute::new("zed", "zeta"))]
    );
}

/// `/login` before the auth list arrived lands once it does.
#[test]
fn login_waits_for_the_auth_list() {
    let (mut state, _dir) = state();
    crate::commands::execute(&mut state, "/login");
    state.auth_providers = vec![provider("zed", AuthState::NotConfigured, &[])];
    let actions = press(&mut state, key(KeyCode::Enter));
    assert_eq!(
        actions,
        vec![Action::Send(Request::Login {
            provider: "zed".to_string()
        })]
    );
}

/// `/login` under ZDR still offers the providers to sign in to.
#[test]
fn login_under_zdr_still_offers_providers() {
    let (mut state, _dir) = state();
    state.config.zdr = pled_harness_types::ZdrMode::Always;
    state.auth_providers = vec![provider("zed", AuthState::NotConfigured, &[])];
    crate::commands::execute(&mut state, "/login");
    assert!(Sources::of(&state).zdr_only);
    let actions = press(&mut state, key(KeyCode::Enter));
    assert_eq!(
        actions,
        vec![Action::Send(Request::Login {
            provider: "zed".to_string()
        })]
    );
}

/// `a` is search text; the account chord switches to the next account, or
/// with one signs in another.
#[test]
fn the_account_chord_switches_or_adds() {
    let (mut state, _dir) = state();
    state.auth_providers = vec![provider("p", AuthState::Configured, &["one", "two"])];
    open(&mut state);
    assert!(press(&mut state, key(KeyCode::Char('a'))).is_empty());
    assert_eq!(palette(&state).query, "a");
    press(&mut state, key(KeyCode::Backspace));
    assert_eq!(
        press(&mut state, alt(KeyCode::Char('a'))),
        vec![Action::Send(Request::SetAuthAccount {
            provider: "p".to_string(),
            label: "two".to_string(),
        })]
    );

    let (mut state, _dir) = self::state();
    state.auth_providers = vec![provider("p", AuthState::Configured, &["one"])];
    open(&mut state);
    assert_eq!(
        press(&mut state, alt(KeyCode::Char('a'))),
        vec![Action::Send(Request::Login {
            provider: "p".to_string()
        })]
    );
}

/// Signing out takes two presses of the logout chord, the first asking in
/// the footer; any other key in between cancels. `ctrl+d` still quits.
#[test]
fn logout_asks_first_and_ctrl_d_still_quits() {
    let (mut state, _dir) = state();
    state.auth_providers = vec![provider("p", AuthState::Configured, &["one"])];
    open(&mut state);
    let alt_x = alt(KeyCode::Char('x'));
    assert!(press(&mut state, alt_x).is_empty(), "the first press asks");
    assert_eq!(palette(&state).confirm_logout.as_deref(), Some("p"));
    let view = draw(&mut state, 120, 34);
    assert!(view.contains("alt+x again to sign out p"), "{view}");
    assert!(press(&mut state, key(KeyCode::Down)).is_empty());
    assert_eq!(palette(&state).confirm_logout, None, "another key cancels");

    press(&mut state, alt_x);
    press(&mut state, key(KeyCode::Esc));
    assert_eq!(palette(&state).confirm_logout, None);
    palette(&state);

    press(&mut state, alt_x);
    assert_eq!(
        press(&mut state, alt_x),
        vec![Action::Send(Request::Logout {
            provider: "p".to_string(),
            label: Some("one".to_string()),
        })]
    );
    assert_eq!(
        press(
            &mut state,
            KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL)
        ),
        vec![Action::Quit]
    );
}

/// A pick writes no prefs; the accepted `SessionUpdated` does, with the
/// route switch recorded in recents.
#[test]
fn prefs_and_recents_follow_the_daemon_not_the_pick() {
    let (mut state, _dir) = state();
    open(&mut state);
    press(&mut state, key(KeyCode::Down));
    use_highlighted(&mut state);
    assert_eq!(pled_harness_config::load_prefs(&state.paths).model, None);
    assert!(state.recent_models.is_empty());

    crate::state::events::apply_event(
        &mut state,
        1,
        pled_harness_types::Event::SessionUpdated(meta("p/b", Effort::Medium, false)),
        Instant::now(),
    );
    assert_eq!(state.recent_models, vec!["p/b", "p/a"]);
    let delta = state
        .take_prefs_write()
        .expect("the switch moves the defaults");
    state.prefs_outbox.post(delta);
    state.prefs_outbox.flush(&state.paths);
    let prefs = pled_harness_config::load_prefs(&state.paths);
    assert_eq!(prefs.model.as_deref(), Some("p/b"));
    assert_eq!(prefs.recent_models, vec!["p/b", "p/a"]);

    crate::state::events::apply_event(
        &mut state,
        2,
        pled_harness_types::Event::SessionUpdated(meta("p/b", Effort::Low, false)),
        Instant::now(),
    );
    assert_eq!(state.recent_models, vec!["p/b", "p/a"]);
    assert_eq!(
        state.take_prefs_write(),
        Some(crate::state::PrefsDelta {
            effort: Some(Effort::Low),
            ..Default::default()
        })
    );
}

#[test]
fn recents_are_unique_and_capped() {
    let (mut state, _dir) = state();
    for i in 0..8 {
        state.push_recent_model(&format!("p/m{i}"));
    }
    state.push_recent_model("p/m5");
    assert_eq!(
        state.recent_models,
        vec!["p/m5", "p/m7", "p/m6", "p/m4", "p/m3"]
    );
}

#[test]
fn model_with_argument_sends_route_then_downgrade_in_order() {
    let (mut state, _dir) = state();
    let actions = crate::commands::execute(&mut state, "/model p/b");
    assert_eq!(
        sequence(&actions),
        vec![
            Request::SetModel(ModelRoute::new("p", "b")),
            Request::SetEffort {
                effort: Effort::Medium
            },
        ]
    );
    assert_eq!(pled_harness_config::load_prefs(&state.paths).model, None);
    assert_eq!(
        notices(&state),
        vec!["p/b does not accept effort high; asking for medium with the switch"]
    );
}

fn notices(state: &AppState) -> Vec<String> {
    state
        .transcript
        .cells
        .iter()
        .filter_map(|cell| {
            if let crate::state::CellKind::Item(pled_harness_types::TranscriptKind::Notice {
                text,
                ..
            }) = &cell.kind
            {
                Some(text.clone())
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn model_on_the_current_route_asks_for_the_effort_alone() {
    let (mut state, _dir) = state();
    state.meta = Some(meta("p/b", Effort::High, false));
    let actions = crate::commands::execute(&mut state, "/model p/b");
    assert_eq!(
        sequence(&actions),
        vec![Request::SetEffort {
            effort: Effort::Medium
        }]
    );
    assert_eq!(
        notices(&state),
        vec!["p/b does not accept effort high; asking for medium"]
    );
}

/// `ctrl+y` is the ZDR mark's second default chord.
#[test]
fn ctrl_y_marks_the_row_zdr_capable() {
    let (mut state, _dir) = state();
    open(&mut state);
    let actions = press(
        &mut state,
        KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL),
    );
    assert!(matches!(
        actions.as_slice(),
        [Action::Send(Request::SetModelFlag { model, flags })]
            if model == "p/a" && flags.zdr_capable
    ));
    assert!(palette(&state).query.is_empty(), "the chord never types");
}

/// Plain `s` and `z` are search text.
#[test]
fn plain_s_and_z_type_into_the_search() {
    let (mut state, _dir) = state();
    open(&mut state);
    typed(&mut state, "sz");
    assert_eq!(palette(&state).query, "sz");
    assert!(state.model_flags.is_empty(), "no mark was toggled");
}

/// A mark chord after a query marks the highlighted match.
#[test]
fn a_mark_after_a_query_marks_the_match() {
    let (mut state, _dir) = state();
    open(&mut state);
    typed(&mut state, "haiku");
    press(&mut state, alt(KeyCode::Char('f')));
    let actions = press(&mut state, alt(KeyCode::Char('z')));
    assert!(matches!(
        actions.as_slice(),
        [Action::Send(Request::SetModelFlag { model, flags })]
            if model == "p/haiku" && flags.zdr_capable && flags.favorite
    ));
    assert!(!state.model_flags.contains_key("p/a"));
    assert_eq!(palette(&state).query, "haiku");
}

/// A full frame at `cols`x`rows`, as the app draws it.
fn draw(state: &mut AppState, cols: u16, rows: u16) -> String {
    let buffer = draw_buffer(state, cols, rows);
    (0..rows)
        .map(|y| {
            (0..cols)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn draw_buffer(state: &mut AppState, cols: u16, rows: u16) -> ratatui::buffer::Buffer {
    // Mark the layer seen, so the palette is drawn full size rather than the
    // first frame of its unfold.
    state.last_focus_key = crate::ui::focus_key(&state.focus);
    let mut terminal =
        ratatui::Terminal::new(ratatui::backend::TestBackend::new(cols, rows)).expect("terminal");
    terminal
        .draw(|frame| {
            let prepared = crate::ui::prepare_frame(frame.area(), state, Instant::now());
            crate::ui::draw(frame, state, &prepared);
        })
        .expect("draw");
    terminal.backend().buffer().clone()
}

/// ANSI-16 and mono: the selected row is one uniform bar across the list.
#[test]
fn a_non_rgb_selection_is_one_uniform_bar() {
    for mode in ["ansi", "mono"] {
        let (mut state, _dir) = state();
        state.config.ui.color = mode.to_string();
        state.apply_runtime_config("ui.color");
        state.models[0].intelligence = Some(42.0);
        state.models[0].pricing = Some(pled_harness_types::Pricing::default());
        open(&mut state);
        let buffer = draw_buffer(&mut state, 120, 34);
        let area = buffer.area;
        let pointer = (0..area.height)
            .flat_map(|y| (0..area.width).map(move |x| (x, y)))
            .find(|&(x, y)| buffer[(x, y)].symbol() == "❯")
            .expect("a selected row");
        let (left, y) = (pointer.0 - 1, pointer.1);
        let right = area.width - 1 - 4;
        let row: String = (pointer.0..right)
            .map(|x| buffer[(x, y)].symbol())
            .collect();
        assert!(row.contains("p/a") && row.contains("free"), "{mode}: {row}");
        let bar = buffer[pointer].style();
        for x in left..=right {
            assert_eq!(buffer[(x, y)].style(), bar, "{mode}: column {x} of {row}");
        }
    }
}

/// Moving inside the visible rows leaves the list where it is.
#[test]
fn the_list_holds_still_while_the_selection_moves_inside_it() {
    let (mut state, _dir) = state();
    state.models = (0..30)
        .map(|n| model("p", &format!("m{n:02}"), None))
        .collect();
    open(&mut state);
    draw(&mut state, 60, 20);
    let mut last = 0;
    for _ in 0..25 {
        press(&mut state, key(KeyCode::Down));
        draw(&mut state, 60, 20);
        last = palette(&state).scroll;
    }
    assert!(last > 0, "the list scrolled");
    let before = draw(&mut state, 60, 20);
    press(&mut state, key(KeyCode::Up));
    let after = draw(&mut state, 60, 20);
    assert_eq!(palette(&state).scroll, last, "no shift on a move inside");
    let names = |view: &str| -> Vec<String> {
        view.lines()
            .filter_map(|line| line.find("p/m").map(|at| line[at + 2..at + 5].to_string()))
            .collect()
    };
    assert_eq!(names(&before), names(&after));
}

/// A catalog with an embedding model next to the chat ones.
fn with_embedding(state: &mut AppState) {
    state.models.push(ModelInfo {
        kind: ModelKind::Embedding,
        ..model("p", "text-embedding-3", None)
    });
}

/// Listed under `all`, like omp; the chat tab leaves it out, its own tab
/// lists it alone.
#[test]
fn kind_tabs_filter_the_list() {
    let (mut state, _dir) = state();
    with_embedding(&mut state);
    open(&mut state);
    let listed = |state: &AppState| -> Vec<String> {
        let src = Sources::of(state);
        palette(state)
            .rows(&src)
            .iter()
            .filter_map(Row::model)
            .map(|m| m.route.model.clone())
            .collect()
    };
    assert!(listed(&state).contains(&"text-embedding-3".to_string()));
    press(&mut state, alt(KeyCode::Right));
    assert!(!listed(&state).contains(&"text-embedding-3".to_string()));
    while palette(&state).kind != Some(ModelKind::Embedding) {
        press(&mut state, alt(KeyCode::Right));
    }
    assert_eq!(listed(&state), vec!["text-embedding-3"]);
}

#[test]
fn an_embedding_model_cannot_become_the_chat_model() {
    let (mut state, _dir) = state();
    with_embedding(&mut state);
    open(&mut state);
    typed(&mut state, "embed");
    let actions = press(&mut state, key(KeyCode::Enter));
    assert!(actions.is_empty(), "nothing sent: {actions:?}");
    assert!(palette(&state).strip.is_none(), "no strip to use it from");
    assert!(
        notices(&state)
            .iter()
            .any(|text| text.contains("not a chat model")),
        "{:?}",
        notices(&state)
    );
}

#[test]
fn the_compaction_chord_sets_and_clears_the_compaction_model() {
    let (mut state, _dir) = state();
    open(&mut state);
    press(&mut state, key(KeyCode::Down));
    assert!(press(&mut state, alt(KeyCode::Char('c'))).is_empty());
    assert_eq!(
        state.config.context.compaction_model.as_deref(),
        Some("p/b")
    );
    palette(&state);
    press(&mut state, alt(KeyCode::Char('c')));
    assert_eq!(state.config.context.compaction_model, None);
}

#[test]
fn an_embedding_model_cannot_compact() {
    let (mut state, _dir) = state();
    with_embedding(&mut state);
    open(&mut state);
    typed(&mut state, "embed");
    press(&mut state, alt(KeyCode::Char('c')));
    assert_eq!(state.config.context.compaction_model, None);
}
