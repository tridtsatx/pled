use pled_harness_config::Prefs;
use pled_harness_types::state::{Mode, SessionMeta};
use pled_harness_types::{Attach, Effort, ModelRoute, SessionId};

use super::inherited_attach;

fn meta(model: &str, effort: Effort, mode: Mode) -> SessionMeta {
    SessionMeta {
        effort,
        mode,
        ..SessionMeta::new(
            SessionId::new("s1"),
            "/p".into(),
            ModelRoute::new("prov", model),
        )
    }
}

fn no_prefs() -> Prefs {
    unreachable!("prefs are read only without a current session")
}

fn parts(attach: Attach) -> (Option<ModelRoute>, Option<Effort>, Option<Mode>) {
    match attach {
        Attach::New {
            model,
            effort,
            mode,
            ..
        } => (model, effort, mode),
        other => unreachable!("not a new session: {other:?}"),
    }
}

#[test]
fn a_new_session_continues_from_the_current_one() {
    let current = meta("big", Effort::High, Mode::Plan);
    let attach = inherited_attach(Some(&current), no_prefs, "/p".into(), None);
    assert_eq!(
        parts(attach),
        (
            Some(ModelRoute::new("prov", "big")),
            Some(Effort::High),
            Some(Mode::Plan)
        )
    );
}

#[test]
fn without_a_session_the_remembered_choices_apply() {
    let prefs = || Prefs {
        model: Some("prov/small".into()),
        effort: Some(Effort::Low),
        mode: Some(Mode::Build),
        ..Prefs::default()
    };
    let attach = inherited_attach(None, prefs, "/p".into(), None);
    assert_eq!(
        parts(attach),
        (
            Some(ModelRoute::new("prov", "small")),
            Some(Effort::Low),
            Some(Mode::Build)
        )
    );
}

#[test]
fn the_very_first_session_leaves_everything_to_the_config_defaults() {
    let attach = inherited_attach(None, Prefs::default, "/p".into(), None);
    assert_eq!(parts(attach), (None, None, None));
}

#[test]
fn an_explicit_model_wins_and_drops_the_other_models_effort() {
    let current = meta("big", Effort::Max, Mode::Plan);
    let other = ModelRoute::new("prov", "other");
    let attach = inherited_attach(Some(&current), no_prefs, "/p".into(), Some(other.clone()));
    assert_eq!(parts(attach), (Some(other), None, Some(Mode::Plan)));
    // The same model keeps its effort.
    let same = ModelRoute::new("prov", "big");
    let attach = inherited_attach(Some(&current), no_prefs, "/p".into(), Some(same.clone()));
    assert_eq!(
        parts(attach),
        (Some(same), Some(Effort::Max), Some(Mode::Plan))
    );
}
