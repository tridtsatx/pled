use pled_harness_types::{Config, ToastLevel, TranscriptKind};

use super::super::{CommandEffect, UiCommand, execute, find_command};
use super::last_fenced_code_block;
use crate::state::{Cell, CellKind, ClientState};

fn push_assistant(state: &mut ClientState, id: u64, text: &str) {
    state.transcript.cells.push_back(Cell {
        id,
        kind: CellKind::Item(TranscriptKind::Assistant {
            text: text.to_owned(),
            complete: true,
        }),
        version: 0,
        ts_ms: id,
        stats: None,
        perm_explain: None,
    });
}

#[test]
fn copy_is_registered_and_extracts_last_assistant_message() {
    assert!(find_command("copy").is_some());
    let mut state: ClientState = ClientState::new(Config::default(), "test".into());
    assert!(execute(&mut state, "/copy").is_empty());

    push_assistant(&mut state, 1, "first reply");
    push_assistant(&mut state, 2, "   ");
    assert_eq!(
        execute(&mut state, "/copy"),
        vec![CommandEffect::Ui(UiCommand::CopyText {
            text: "first reply".into(),
            code_only: false,
        })]
    );

    assert!(execute(&mut state, "/copy bogus").is_empty());
}

#[test]
fn copy_code_finds_last_fenced_block_across_assistant_messages() {
    let mut state: ClientState = ClientState::new(Config::default(), "test".into());
    push_assistant(&mut state, 1, "```rust\nfn a() {}\n```\ntext");
    push_assistant(&mut state, 2, "no code here");
    state.transcript.cells.push_back(Cell {
        id: 3,
        kind: CellKind::Item(TranscriptKind::Notice {
            level: ToastLevel::Info,
            text: "```ignored```".into(),
        }),
        version: 0,
        ts_ms: 3,
        stats: None,
        perm_explain: None,
    });

    assert_eq!(
        execute(&mut state, "/copy code"),
        vec![CommandEffect::Ui(UiCommand::CopyText {
            text: "fn a() {}".into(),
            code_only: true,
        })]
    );

    let mut empty: ClientState = ClientState::new(Config::default(), "test".into());
    push_assistant(&mut empty, 1, "plain text only");
    assert!(execute(&mut empty, "/copy code").is_empty());
}

#[test]
fn fenced_code_parser_handles_nesting_tildes_and_unclosed_blocks() {
    let md = "Intro\n````markdown\n```rust\nfn x() {}\n```\n````\nEnd";
    assert_eq!(
        last_fenced_code_block(md),
        Some("```rust\nfn x() {}\n```".to_owned())
    );

    let tilde = "~~~sh\r\necho hi\r\n~~~\r\n";
    assert_eq!(last_fenced_code_block(tilde), Some("echo hi".to_owned()));

    let unclosed = "before\n```py\nprint(1)\nprint(2)";
    assert_eq!(
        last_fenced_code_block(unclosed),
        Some("print(1)\nprint(2)".to_owned())
    );
    assert_eq!(last_fenced_code_block("inline `code` only"), None);
}
