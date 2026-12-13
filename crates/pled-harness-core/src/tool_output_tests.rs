//! Paging a call's whole output: from the task spool while it is held, from the stored
//! result when it is not.

use std::time::Duration;

use pled_harness_exec::{TaskSpec, WaitResult};
use pled_harness_types::{AgentId, CallId, TaskId};

use super::*;
use crate::tool_inspection::record_tool_call;
use crate::tool_inspection::tool_inspection_tests::memory;

async fn record(session: &Arc<Session>, call: &CallId, result: &str, task: Option<&TaskId>) {
    record_tool_call(
        session,
        &AgentId::main(),
        call,
        "bash",
        &serde_json::json!({}),
        Some(result),
        false,
        &[],
        &[],
        task,
    )
    .await
    .expect("persist");
}

/// Every page from the start, joined; the number of pages read.
async fn read_all(
    session: &Arc<Session>,
    call: &CallId,
    max: u32,
) -> (String, usize, ToolOutputPage) {
    let mut text = String::new();
    let mut offset = 0;
    let mut pages = 0;
    loop {
        let page = read_tool_output(session, &AgentId::main(), call, offset, max)
            .await
            .expect("page");
        text.push_str(&page.text);
        pages += 1;
        match page.next {
            Some(next) => offset = next,
            None => return (text, pages, page),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_held_spool_is_paged_in_full_past_what_the_result_kept() {
    let (_temp, session) = memory().await;
    let spec = TaskSpec::new(
        session.id.clone(),
        AgentId::main(),
        "i=0; while [ $i -lt 400 ]; do echo \"row $i é\"; i=$((i+1)); done".to_string(),
        std::env::current_dir().unwrap(),
    );
    let info = session.tasks.spawn(spec).await.expect("spawn");
    let ended = match session
        .tasks
        .wait(&info.id, Duration::from_secs(15), false)
        .await
    {
        WaitResult::Ended(ended) => ended,
        other => panic!("expected Ended, got {other:?}"),
    };
    let whole = std::fs::read_to_string(&ended.output_path).expect("spool");
    let call = CallId::generate();
    record(
        &session,
        &call,
        "row 0 é\n[... bytes omitted ...]\nrow 399 é\n",
        Some(&info.id),
    )
    .await;

    let (text, pages, last) = read_all(&session, &call, 512).await;
    assert_eq!(text, whole);
    assert!(pages > 3, "512-byte pages of a {} byte output", whole.len());
    assert_eq!(last.task, Some(info.id.clone()));
    assert_eq!(last.total_bytes, whole.len() as u64);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_spool_the_stored_result_is_paged_and_says_so() {
    let (_temp, session) = memory().await;
    let call = CallId::generate();
    let stored = "stored line\n".repeat(100);
    // A task the manager never held: its spool is not there.
    record(&session, &call, &stored, Some(&TaskId::new("tsk_gone"))).await;

    let (text, pages, last) = read_all(&session, &call, 300).await;
    assert_eq!(text, stored);
    assert!(pages > 1);
    assert_eq!(last.task, None);
    assert_eq!(last.total_bytes, stored.len() as u64);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_ran_no_command_pages_its_stored_result() {
    let (_temp, session) = memory().await;
    let call = CallId::generate();
    record(&session, &call, "grep result\n", None).await;
    let page = read_tool_output(&session, &AgentId::main(), &call, 0, 0)
        .await
        .expect("page");
    assert_eq!(
        (page.text.as_str(), page.next, page.task),
        ("grep result\n", None, None)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_call_or_agent_is_an_error() {
    let (_temp, session) = memory().await;
    let call = CallId::generate();
    assert!(
        read_tool_output(&session, &AgentId::main(), &call, 0, 0)
            .await
            .is_err()
    );
    assert!(
        read_tool_output(&session, &AgentId::new("agt_nobody"), &call, 0, 0)
            .await
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_never_exceeds_the_cap_whatever_the_client_asks() {
    let (_temp, session) = memory().await;
    let call = CallId::generate();
    record(
        &session,
        &call,
        &"x".repeat(MAX_TOOL_OUTPUT_PAGE_BYTES as usize * 2),
        None,
    )
    .await;
    let page = read_tool_output(&session, &AgentId::main(), &call, 0, u32::MAX)
        .await
        .expect("page");
    assert_eq!(page.text.len(), MAX_TOOL_OUTPUT_PAGE_BYTES as usize);
    assert!(page.next.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tail_offset_asks_for_the_last_page_on_a_whole_line() {
    let (_temp, session) = memory().await;
    let call = CallId::generate();
    let stored: String = (0..200).map(|i| format!("line {i:03}\n")).collect();
    record(&session, &call, &stored, None).await;

    let page = read_tool_output(&session, &AgentId::main(), &call, TOOL_OUTPUT_TAIL, 100)
        .await
        .expect("page");
    assert_eq!(page.next, None, "the last page ends the output");
    assert!(
        page.text.starts_with("line "),
        "starts on a line: {:?}",
        page.text
    );
    assert!(page.text.ends_with("line 199\n"));
    assert!(page.text.len() <= 100);
    assert_eq!(page.offset as usize + page.text.len(), stored.len());
    assert!(stored[page.offset as usize..].starts_with(&page.text));

    // An output that fits one page: the tail page is the whole of it.
    let small = CallId::generate();
    record(&session, &small, "a\nb\n", None).await;
    let page = read_tool_output(&session, &AgentId::main(), &small, TOOL_OUTPUT_TAIL, 100)
        .await
        .expect("page");
    assert_eq!((page.offset, page.text.as_str()), (0, "a\nb\n"));
}
