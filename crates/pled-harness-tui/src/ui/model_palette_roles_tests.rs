use pled_harness_types::{Config, ModelInfo, ModelKind, ModelRoute, SessionId, SessionMeta};

use super::*;

fn state() -> (AppState, tempfile::TempDir) {
    let mut state = AppState::new(Config::default(), "test".into(), 120, 34);
    let dir = tempfile::tempdir().expect("tempdir");
    state.paths = pled_harness_config::Paths::under(dir.path());
    state.meta = Some(SessionMeta::new(
        SessionId::new("ses_roles"),
        std::path::PathBuf::from("/tmp"),
        ModelRoute::new("p", "a"),
    ));
    (state, dir)
}

fn chat(id: &str) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new("p", id),
        ..Default::default()
    }
}

#[test]
fn roles_read_the_session_and_the_config() {
    let (mut state, _dir) = state();
    assert_eq!(current(&state, Role::Session).as_deref(), Some("p/a"));
    assert_eq!(current(&state, Role::Compaction), None);
    state.config.session.title_model = Some(" ".to_string());
    assert_eq!(current(&state, Role::Title), None, "blank is unset");
    state.config.context.compaction_model = Some("p/a".to_string());
    assert_eq!(
        held_by(&state, &ModelRoute::new("p", "a")),
        vec![Role::Session, Role::Compaction]
    );
    assert_eq!(assigned_count(&state), (2, 7));
}

#[test]
fn offered_roles_follow_the_kind_and_fusion() {
    let (mut state, _dir) = state();
    assert_eq!(offered(&state, &chat("b")).len(), 5);
    let image = ModelInfo {
        kind: ModelKind::Image,
        ..chat("img")
    };
    assert!(offered(&state, &image).is_empty());
    state.config.ui.fusion = Some(pled_harness_types::config::FusionConfig {
        planner: "p/a".to_string(),
        implementer: "p/a".to_string(),
    });
    assert_eq!(offered(&state, &chat("b")).len(), 7);
}

#[test]
fn toggling_writes_the_config_and_toggles_back() {
    let (mut state, _dir) = state();
    let route = ModelRoute::new("p", "b");
    toggle(&mut state, Role::Explain, &route);
    assert_eq!(
        state.config.permissions.explain_model.as_deref(),
        Some("p/b")
    );
    let file = std::fs::read_to_string(state.paths.config_file()).expect("written");
    assert!(file.contains("explain_model"), "{file}");
    toggle(&mut state, Role::Explain, &route);
    assert_eq!(state.config.permissions.explain_model, None);
    toggle(&mut state, Role::Default, &route);
    assert_eq!(state.config.provider.default.as_deref(), Some("p/b"));
    assert!(toggle(&mut state, Role::Session, &route).is_empty());
}

#[test]
fn fusion_halves_need_a_pair_and_clear_together() {
    let (mut state, _dir) = state();
    let route = ModelRoute::new("p", "b");
    toggle(&mut state, Role::Planner, &route);
    assert_eq!(state.config.ui.fusion, None, "no half pair is written");
    state.config.ui.fusion = Some(pled_harness_types::config::FusionConfig {
        planner: "p/a".to_string(),
        implementer: "p/a".to_string(),
    });
    toggle(&mut state, Role::Planner, &route);
    let fusion = state.config.ui.fusion.clone().expect("on");
    assert_eq!(
        (fusion.planner.as_str(), fusion.implementer.as_str()),
        ("p/b", "p/a")
    );
    clear(&mut state, Role::Implementer);
    assert_eq!(state.config.ui.fusion, None);
}
