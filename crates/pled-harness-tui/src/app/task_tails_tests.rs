use std::time::Instant;

use pled_harness_types::{CallId, Config, TaskId, ToolStatus, TranscriptItem, TranscriptKind};

use super::*;

fn state_with_card(task: &str) -> AppState {
    let mut state = AppState::new(Config::default(), "test".into(), 100, 30);
    state.transcript.upsert(
        TranscriptItem {
            seq: 1,
            agent: pled_harness_types::AgentId::main(),
            ts_ms: 1,
            kind: TranscriptKind::ToolCall {
                call_id: CallId::new("c1"),
                name: "bash".into(),
                title: "bash sleep 9".into(),
                intent: None,
                status: ToolStatus::Backgrounded,
                preview: format!("task {task} running in background"),
                diff: None,
                duration_ms: None,
                task: Some(TaskId::new(task)),
            },
        },
        Instant::now(),
    );
    state
}

fn output(lines: &[&str]) -> Result<Reply, ClientError> {
    Ok(Reply::TaskOutput {
        task: TaskId::new("tsk_1"),
        lines: lines.iter().map(|l| (*l).to_owned()).collect(),
        total_lines: lines.len() as u64,
    })
}

/// The context of a state that has no session yet: the pending attach's.
fn context(state: &mut AppState) -> SessionContext {
    state.begin_attach(pled_harness_types::Attach::New {
        cwd: std::path::PathBuf::from("/tmp"),
        model: None,
        effort: None,
        mode: None,
    })
}

/// A read booked as the draw path does, so the answer has someone waiting for it.
fn book(state: &mut AppState, task: &TaskId) {
    assert!(state.transcript.task_tails.want(task));
    state.transcript.task_tails.take_requests();
}

#[test]
fn an_answer_is_filed_and_redraws_the_card() {
    let task = TaskId::new("tsk_1");
    let mut state = state_with_card("tsk_1");
    book(&mut state, &task);
    state.dirty = false;
    let version = state.transcript.cells[0].version;

    let context = context(&mut state);
    fold(
        &mut state,
        Landed {
            context,
            client_context: ClientEventContext::unscoped(),
            task: task.clone(),
            result: output(&["one", "two"]),
        },
    );

    assert!(state.dirty);
    assert_ne!(state.transcript.cells[0].version, version);
    assert_eq!(
        state.transcript.task_tails.get(&task).map(|t| &*t.text),
        Some("one\ntwo")
    );
}

#[test]
fn a_failed_read_settles_the_card_without_output() {
    let task = TaskId::new("tsk_1");
    let mut state = state_with_card("tsk_1");
    book(&mut state, &task);

    let context = context(&mut state);
    fold(
        &mut state,
        Landed {
            context,
            client_context: ClientEventContext::unscoped(),
            task: task.clone(),
            result: Err(ClientError::Disconnected),
        },
    );

    let held = state.transcript.task_tails.get(&task);
    assert_eq!(held.map(|t| t.text.as_str()), Some(""));
    assert!(!state.transcript.task_tails.want(&task), "not asked again");
}

#[test]
fn an_answer_for_another_session_is_dropped_and_the_task_may_be_asked_again() {
    let task = TaskId::new("tsk_1");
    let mut state = state_with_card("tsk_1");
    book(&mut state, &task);
    let mut stale = context(&mut state);
    stale.deferred_epoch = stale.deferred_epoch.wrapping_add(1);

    fold(
        &mut state,
        Landed {
            context: stale,
            client_context: ClientEventContext::unscoped(),
            task: task.clone(),
            result: output(&["late"]),
        },
    );

    assert!(state.transcript.task_tails.get(&task).is_none());
    assert!(state.transcript.task_tails.want(&task));
}
