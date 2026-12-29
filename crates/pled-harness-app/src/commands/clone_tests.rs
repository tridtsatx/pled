use std::path::PathBuf;

use pled_harness_types::{
    Config, Effort, Mode, ModelRoute, Request, SessionId, SessionMeta, TranscriptKind,
};

use super::{CommandEffect, execute, find_command, matching};
use crate::action::Action;
use crate::state::{Cell, CellKind, ClientState, is_persisted_item_seq};

fn item_seq(message_seq: u64, index: u64) -> u64 {
    (1u64 << 48) + message_seq * (2 * (1 << 16)) + (1 << 16) + index
}

fn state_with_session() -> ClientState {
    let mut state = ClientState::new(Config::default(), "test".into());
    state.session.meta = Some(SessionMeta {
        id: SessionId::new("ses_active"),
        name: Some("Main".into()),
        cwd: PathBuf::from("/work"),
        git_branch: None,
        git_dirty: None,
        created_at_ms: 1,
        updated_at_ms: 1,
        model: ModelRoute::new("mock", "m"),
        effort: Effort::Medium,
        auto_effort: pled_harness_types::AutoEffortMode::Off,
        mode: Mode::Build,
        first_prompt: None,
        zdr: false,
        pinned: false,
        fusion: None,
        attached: Vec::new(),
        parent_session: None,
        branched_from_seq: None,
    });
    state
}

#[test]
fn clone_branch_and_fork_are_registered_and_completable() {
    for name in ["clone", "branch", "fork"] {
        let cmd = find_command(name).expect("command must be registered");
        assert!(!cmd.help.is_empty());
        assert!(matching(name).iter().any(|c| c.name == name));
    }
}

#[test]
fn clone_sends_full_clone_while_branch_and_fork_target_latest_persisted_item() {
    let mut state = state_with_session();
    let user_seq = item_seq(0, 0);
    let done_assistant_seq = item_seq(1, 0);
    let streaming_assistant_seq = item_seq(2, 0);
    state.session.transcript.cells.extend([
        Cell {
            id: user_seq,
            kind: CellKind::Item(TranscriptKind::User { text: "hi".into() }),
            version: 0,
            ts_ms: 1,
            stats: None,
            perm_explain: None,
        },
        Cell {
            id: done_assistant_seq,
            kind: CellKind::Item(TranscriptKind::Assistant {
                text: "hello".into(),
                complete: true,
            }),
            version: 0,
            ts_ms: 2,
            stats: None,
            perm_explain: None,
        },
        Cell {
            id: streaming_assistant_seq,
            kind: CellKind::Item(TranscriptKind::Assistant {
                text: "typing".into(),
                complete: false,
            }),
            version: 0,
            ts_ms: 3,
            stats: None,
            perm_explain: None,
        },
        Cell {
            id: (1u64 << 63) | 7,
            kind: CellKind::Item(TranscriptKind::Notice {
                level: pled_harness_types::ToastLevel::Info,
                text: "live notice".into(),
            }),
            version: 0,
            ts_ms: 4,
            stats: None,
            perm_explain: None,
        },
    ]);

    assert!(is_persisted_item_seq(done_assistant_seq));
    assert!(!is_persisted_item_seq((1u64 << 48) + 2 * (1 << 16)));
    assert!(!is_persisted_item_seq((1u64 << 63) | 7));

    assert_eq!(
        execute(&mut state, "/clone   My  Copy "),
        vec![CommandEffect::Action(Action::Send(Request::CloneSession {
            session: SessionId::new("ses_active"),
            upto_item_seq: None,
            exclusive: false,
            name: Some("My Copy".into()),
        }))]
    );

    assert_eq!(
        execute(&mut state, "/branch"),
        vec![CommandEffect::Action(Action::Send(Request::CloneSession {
            session: SessionId::new("ses_active"),
            upto_item_seq: Some(done_assistant_seq),
            exclusive: false,
            name: None,
        }))]
    );

    assert_eq!(
        execute(&mut state, "/fork alt"),
        vec![CommandEffect::Action(Action::Send(Request::CloneSession {
            session: SessionId::new("ses_active"),
            upto_item_seq: Some(done_assistant_seq),
            exclusive: false,
            name: Some("alt".into()),
        }))]
    );
}

#[test]
fn clone_without_active_session_warns_instead_of_sending() {
    let mut state: ClientState = ClientState::new(Config::default(), "test".into());
    assert!(execute(&mut state, "/clone").is_empty());
    assert!(execute(&mut state, "/branch").is_empty());
    assert!(execute(&mut state, "/fork").is_empty());
}
