use std::path::PathBuf;

use pled_harness_types::{
    Config, NetworkPolicy, Request, SandboxConsentRequest, SandboxMode, SandboxStatus,
    TranscriptKind,
};

use super::run;
use crate::action::Action;
use crate::commands::{CommandEffect, execute};
use crate::state::ClientState;
use crate::state::transcript::CellKind;

fn state(pending: bool, approved: bool) -> ClientState {
    let mut state = ClientState::new(Config::default(), "0.1.0".into());
    state.sandbox_status = Some(Box::new(SandboxStatus {
        mode: SandboxMode::Default,
        network: NetworkPolicy::Full,
        project_root: PathBuf::from("/p"),
        pending_consent: pending.then(|| SandboxConsentRequest {
            project_root: PathBuf::from("/p"),
            file: PathBuf::from("/p/.pled/sandbox.toml"),
            sha256: "abc".into(),
            allow_read: vec![],
            allow_write: vec![PathBuf::from("/w")],
            network_allow: vec![],
        }),
        consent_approved: approved,
        degraded: None,
        warnings: vec![],
    }));
    state
}

fn last_notice(state: &ClientState) -> String {
    state
        .transcript
        .cells
        .iter()
        .rev()
        .find_map(|cell| match &cell.kind {
            CellKind::Item(TranscriptKind::Notice { text, .. }) => Some(text.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

#[test]
fn approve_requires_the_reviewed_request_and_clears_a_denial() {
    let mut s = state(true, false);
    s.sandbox_dismissed = Some("abc".into());
    assert!(run(&mut s, "approve").is_empty());
    assert!(last_notice(&s).contains("/w"));
    assert!(last_notice(&s).contains("/sandbox approve abc"));
    assert_eq!(
        run(&mut s, "approve abc"),
        [Action::Send(Request::SandboxApprove {
            sha256: "abc".into()
        })]
    );
    assert_eq!(s.sandbox_dismissed, None);
}

#[test]
fn approve_with_nothing_pending_explains_instead_of_sending() {
    let mut s = state(false, false);
    assert!(run(&mut s, "approve").is_empty());
    assert!(last_notice(&s).contains("Nothing to approve"));
}

#[test]
fn deny_hides_the_prompt_locally_without_a_request() {
    let mut s = state(true, false);
    assert!(run(&mut s, "deny").is_empty());
    assert_eq!(s.sandbox_dismissed.as_deref(), Some("abc"));
}

#[test]
fn revoke_needs_an_approval_and_status_never_prints_the_cache() {
    let mut s = state(false, true);
    assert_eq!(
        run(&mut s, "revoke"),
        [Action::Send(Request::SandboxRevoke)]
    );
    let mut none = state(false, false);
    assert!(run(&mut none, "revoke").is_empty());
    assert!(last_notice(&none).contains("No approved"));
    for arg in ["status", ""] {
        assert_eq!(run(&mut s, arg), [Action::Send(Request::SandboxStatus)]);
        assert!(!last_notice(&s).contains("sandbox default"));
    }
}

#[test]
fn only_a_new_reply_can_be_shown_after_a_refresh() {
    let mut s = state(false, true);
    assert_eq!(
        run(&mut s, "status"),
        [Action::Send(Request::SandboxStatus)]
    );
    assert!(s.sandbox_status.is_none());
    s.sandbox_status = state(true, false).sandbox_status;
    assert!(run(&mut s, "show").is_empty());
    assert!(last_notice(&s).contains("/w"));
    assert!(!last_notice(&s).contains("/sandbox revoke"));
}

#[test]
fn without_a_status_it_asks_the_daemon_and_junk_prints_usage() {
    let mut s: ClientState = ClientState::new(Config::default(), "0.1.0".into());
    assert_eq!(
        run(&mut s, "status"),
        [Action::Send(Request::SandboxStatus)]
    );
    let mut s = state(false, false);
    assert!(run(&mut s, "frobnicate").is_empty());
    assert!(last_notice(&s).starts_with("Usage: /sandbox"));
}

#[test]
fn a_new_status_cannot_be_approved_with_a_previous_preview() {
    let mut s = state(true, false);
    assert!(run(&mut s, "approve").is_empty());
    let pending = s
        .sandbox_status
        .as_mut()
        .unwrap()
        .pending_consent
        .as_mut()
        .unwrap();
    pending.sha256 = "def".into();
    pending.allow_write = vec!["/different".into()];
    assert!(run(&mut s, "approve abc").is_empty());
    assert!(last_notice(&s).contains("/different"));
    assert!(last_notice(&s).contains("/sandbox approve def"));
}

#[test]
fn the_slash_line_reaches_the_command() {
    let mut s = state(true, false);
    let effects = execute(&mut s, "/sandbox approve abc");
    assert_eq!(
        effects,
        [CommandEffect::Action(Action::Send(
            Request::SandboxApprove {
                sha256: "abc".into()
            }
        ))]
    );
}
