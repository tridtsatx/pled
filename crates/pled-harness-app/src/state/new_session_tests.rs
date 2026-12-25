use std::path::Path;

use pled_harness_config::Prefs;
use pled_harness_types::state::{Mode, SessionMeta};
use pled_harness_types::{Attach, Effort, ModelRoute, NewSessionDir, NewSessionModel, SessionId};

use super::{inherited_attach, resolve_new_session_attach, resolve_new_session_cwd};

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

#[test]
fn resolve_new_session_cwd_honors_all_modes_and_fallbacks() {
    let home = Path::new("/home/alice");
    let last = Path::new("/work/last");
    let launch = Path::new("/work/launch");

    assert_eq!(
        resolve_new_session_cwd(NewSessionDir::Home, None, last, launch, Some(home)),
        Path::new("/home/alice")
    );
    assert_eq!(
        resolve_new_session_cwd(NewSessionDir::Home, None, last, launch, None),
        Path::new("/work/launch")
    );
    assert_eq!(
        resolve_new_session_cwd(NewSessionDir::Last, None, last, launch, Some(home)),
        Path::new("/work/last")
    );
    assert_eq!(
        resolve_new_session_cwd(NewSessionDir::Launch, None, last, launch, Some(home)),
        Path::new("/work/launch")
    );
    assert_eq!(
        resolve_new_session_cwd(
            NewSessionDir::Custom,
            Some(" ~/projects/app "),
            last,
            launch,
            Some(home)
        ),
        Path::new("/home/alice/projects/app")
    );
    assert_eq!(
        resolve_new_session_cwd(NewSessionDir::Custom, Some("~"), last, launch, Some(home)),
        Path::new("/home/alice")
    );
    assert_eq!(
        resolve_new_session_cwd(
            NewSessionDir::Custom,
            Some("/opt/repo"),
            last,
            launch,
            Some(home)
        ),
        Path::new("/opt/repo")
    );
    assert_eq!(
        resolve_new_session_cwd(NewSessionDir::Custom, Some("   "), last, launch, Some(home)),
        Path::new("/home/alice")
    );
    assert_eq!(
        resolve_new_session_cwd(NewSessionDir::Custom, None, last, launch, None),
        Path::new("/work/launch")
    );
}

#[test]
fn resolve_new_session_attach_honors_model_policy() {
    let current = meta("deepseek-v4.1", Effort::Max, Mode::Bypass);

    let last = resolve_new_session_attach(
        NewSessionModel::Last,
        None,
        Some(&current),
        no_prefs,
        "/p".into(),
        None,
    );
    assert_eq!(
        parts(last),
        (
            Some(ModelRoute::new("prov", "deepseek-v4.1")),
            Some(Effort::Max),
            Some(Mode::Bypass)
        )
    );

    let def = resolve_new_session_attach(
        NewSessionModel::Default,
        None,
        Some(&current),
        no_prefs,
        "/p".into(),
        None,
    );
    assert_eq!(parts(def), (None, None, Some(Mode::Bypass)));

    let custom = resolve_new_session_attach(
        NewSessionModel::Custom,
        Some(" openai/gpt-5 "),
        Some(&current),
        no_prefs,
        "/p".into(),
        None,
    );
    assert_eq!(
        parts(custom),
        (
            Some(ModelRoute::new("openai", "gpt-5")),
            None,
            Some(Mode::Bypass)
        )
    );

    let custom_empty = resolve_new_session_attach(
        NewSessionModel::Custom,
        Some("   "),
        Some(&current),
        no_prefs,
        "/p".into(),
        None,
    );
    assert_eq!(
        parts(custom_empty),
        (
            Some(ModelRoute::new("prov", "deepseek-v4.1")),
            Some(Effort::Max),
            Some(Mode::Bypass)
        )
    );
}
