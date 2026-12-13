use pled_harness_types::{Config, ModelInfo, ModelKind, ModelRoute, Request};

use super::{Resolved, edit_distance, resolve};
use crate::action::Action;
use crate::commands::{CommandEffect, UiCommand};
use crate::state::ClientState;

fn chat(provider: &str, model: &str) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, model),
        display_name: model.to_string(),
        kind: ModelKind::Chat,
        ..Default::default()
    }
}

fn state_with(models: Vec<ModelInfo>) -> ClientState {
    let mut state = ClientState::new(Config::default(), "0.1.0".into());
    state.models = models;
    state
}

#[test]
fn a_bare_name_resolves_exactly_then_fuzzily_within_chat_models() {
    let models = vec![
        chat("openai", "gpt-5.5"),
        chat("anthropic", "claude-opus"),
        ModelInfo {
            kind: ModelKind::Embedding,
            ..chat("openai", "text-embedding-3")
        },
    ];
    assert_eq!(
        resolve(&models, "GPT-5.5"),
        Resolved::One(ModelRoute::new("openai", "gpt-5.5"))
    );
    assert_eq!(
        resolve(&models, "opus"),
        Resolved::One(ModelRoute::new("anthropic", "claude-opus"))
    );
    // The embedding model is never a candidate, not even as the closest.
    assert!(
        matches!(resolve(&models, "embedding"), Resolved::Closest(r) if r.model != "text-embedding-3")
    );
}

#[test]
fn the_same_model_on_two_providers_is_ambiguous() {
    let models = vec![chat("a", "gpt-5.5"), chat("b", "gpt-5.5")];
    assert_eq!(resolve(&models, "gpt-5.5"), Resolved::Ambiguous);
}

#[test]
fn model_bare_name_switches_to_the_one_match() {
    let mut state = state_with(vec![chat("openai", "gpt-5.5")]);
    let effects = crate::commands::execute(&mut state, "/model gpt-5.5");
    let want = Request::SetModel(ModelRoute::new("openai", "gpt-5.5"));
    let sent = effects.iter().any(|e| match e {
        CommandEffect::Action(Action::Send(request)) => *request == want,
        CommandEffect::Action(Action::SendSequence { requests }) => requests.contains(&want),
        _ => false,
    });
    assert!(sent, "{effects:?}");
}

#[test]
fn model_ambiguous_name_opens_the_palette_on_the_query() {
    let mut state = state_with(vec![chat("a", "gpt-5.5"), chat("b", "gpt-5.5")]);
    let effects = crate::commands::execute(&mut state, "/model gpt-5.5");
    assert_eq!(
        effects,
        vec![CommandEffect::Ui(UiCommand::ModelPicker {
            query: Some("gpt-5.5".into()),
        })]
    );
}

#[test]
fn model_unknown_name_names_the_closest() {
    let mut state = state_with(vec![chat("openai", "gpt-5.5"), chat("x", "llama")]);
    let actions = crate::commands::execute(&mut state, "/model gtp-5.4");
    assert!(actions.is_empty(), "{actions:?}");
    let text = state
        .transcript
        .cells
        .iter()
        .rev()
        .find_map(|c| match &c.kind {
            crate::state::CellKind::Item(pled_harness_types::TranscriptKind::Notice {
                text,
                ..
            }) => Some(text.clone()),
            _ => None,
        })
        .expect("a notice");
    assert!(text.contains("Closest: openai/gpt-5.5"), "{text}");
}

#[test]
fn edit_distance_counts_single_char_edits() {
    assert_eq!(edit_distance("kitten", "sitting"), 3);
    assert_eq!(edit_distance("", "abc"), 3);
    assert_eq!(edit_distance("same", "same"), 0);
}
