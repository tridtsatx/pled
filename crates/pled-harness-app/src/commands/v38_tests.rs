use pled_harness_types::{Config, Request};

use super::{CommandEffect, UiCommand, execute, find_command};
use crate::action::Action;
use crate::state::ClientState;

#[test]
fn usage_is_registered_and_opens_usage_view() {
    assert!(find_command("usage").is_some());
    let mut state: ClientState = ClientState::new(Config::default(), "test".into());
    assert_eq!(
        execute(&mut state, "/usage"),
        vec![CommandEffect::Ui(UiCommand::OpenUsage)]
    );
}

#[test]
fn plugins_adapt_sends_adapt_plugin_skill_prompt_without_changing_marketplace() {
    let mut state: ClientState = ClientState::new(Config::default(), "test".into());
    let before = state.config.plugins.marketplace.clone();

    let effects = execute(&mut state, "/plugins adapt ./my-plugin");
    assert_eq!(state.config.plugins.marketplace, before);
    assert_eq!(
        effects,
        vec![CommandEffect::Action(Action::Send(Request::UserMessage {
            text: "Use the skill tool to load the \"adapt-plugin\" skill, then follow it.\n\n./my-plugin".into(),
            images: Vec::new(),
            message_id: None,
            attachments: Vec::new(),
            files: Vec::new(),
        }))]
    );

    let effects_bare = execute(&mut state, "/plugins adapt");
    assert_eq!(
        effects_bare,
        vec![CommandEffect::Action(Action::Send(Request::UserMessage {
            text: "Use the skill tool to load the \"adapt-plugin\" skill, then follow it.".into(),
            images: Vec::new(),
            message_id: None,
            attachments: Vec::new(),
            files: Vec::new(),
        }))]
    );
    assert_eq!(state.config.plugins.marketplace, before);
}
