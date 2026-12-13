use pled_harness_types::{AgentId, Config, TranscriptItem, TranscriptKind};

use super::last_code_block;
use crate::state::ClientState;

fn state_with_answers(answers: &[&str]) -> ClientState {
    let mut state = ClientState::new(Config::default(), "0.1.0".into());
    let items = answers
        .iter()
        .enumerate()
        .map(|(i, text)| TranscriptItem {
            seq: i as u64 + 1,
            agent: AgentId::main(),
            ts_ms: 1,
            kind: TranscriptKind::Assistant {
                text: (*text).to_string(),
                complete: true,
            },
        })
        .collect();
    state.transcript.reset(items, false);
    state
}

#[test]
fn copy_takes_the_last_answer_and_copy_code_its_last_block() {
    let last = "Here:\n```rust\nfn a() {}\n```\nand\n~~~\nb\n~~~\ndone";
    let mut state = state_with_answers(&["old answer", last]);

    crate::commands::execute(&mut state, "/copy");
    assert_eq!(
        state.pending_copy.take().map(|c| c.text).as_deref(),
        Some(last)
    );

    crate::commands::execute(&mut state, "/copy code");
    assert_eq!(
        state.pending_copy.take().map(|c| c.text).as_deref(),
        Some("b")
    );
}

#[test]
fn copy_with_nothing_to_copy_says_so() {
    let mut state = state_with_answers(&[]);
    crate::commands::execute(&mut state, "/copy");
    assert!(state.pending_copy.is_none());
    let mut state = state_with_answers(&["no code here"]);
    crate::commands::execute(&mut state, "/copy code");
    assert!(state.pending_copy.is_none());
}

#[test]
fn fences_close_only_on_their_own_marker_and_an_open_one_runs_to_the_end() {
    assert_eq!(
        last_code_block("````md\n```\ninner\n```\n````").as_deref(),
        Some("```\ninner\n```")
    );
    assert_eq!(
        last_code_block("```\nopen\ntail").as_deref(),
        Some("open\ntail")
    );
    assert_eq!(last_code_block("plain"), None);
}
