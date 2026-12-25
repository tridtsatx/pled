use pled_harness_types::Config;

use super::{CommandEffect, UiCommand, execute, find_command, matching};
use crate::state::ClientState;

#[test]
fn bug_and_feedback_are_registered_and_completable() {
    for name in ["bug", "feedback"] {
        let cmd = find_command(name).expect("command must be registered");
        assert!(!cmd.help.is_empty());
        assert!(matching(name).iter().any(|c| c.name == name));
    }
}

#[test]
fn bug_and_feedback_preserve_multiline_raw_arg() {
    let mut state: ClientState = ClientState::new(Config::default(), "test".into());
    assert_eq!(
        execute(&mut state, "/bug"),
        vec![CommandEffect::Ui(UiCommand::OpenBugReport {
            initial_text: None,
        })]
    );
    assert_eq!(
        execute(&mut state, "/bug line 1\nline 2  "),
        vec![CommandEffect::Ui(UiCommand::OpenBugReport {
            initial_text: Some("line 1\nline 2".into()),
        })]
    );
    assert_eq!(
        execute(&mut state, "/feedback"),
        vec![CommandEffect::Ui(UiCommand::OpenFeedback {
            initial_text: None,
        })]
    );
    assert_eq!(
        execute(&mut state, "/feedback   add dark mode\ntoggle"),
        vec![CommandEffect::Ui(UiCommand::OpenFeedback {
            initial_text: Some("add dark mode\ntoggle".into()),
        })]
    );
}
