use pled_harness_types::{
    AgentId, AgentKind, AgentStatus, CallId, Effort, ModelRoute, ToolStatus, TranscriptItem,
    TranscriptKind,
};

use super::*;

fn sample_agent(status: AgentStatus) -> AgentInfo {
    AgentInfo {
        id: AgentId::new("agt_1"),
        name: "audit settings".to_owned(),
        kind: AgentKind::Sub,
        status,
        activity: Some("Reading registry.rs".to_owned()),
        started_at_ms: 1_000,
        finished_at_ms: None,
        tokens_in: 12_000,
        tokens_out: 4_000,
        model: ModelRoute::new("anthropic", "sonnet-4.5"),
        effort: Effort::Medium,
        parent: Some(AgentId::main()),
        summary: None,
        error: None,
    }
}

fn tool_item(seq: u64, name: &str, title: &str) -> TranscriptItem {
    TranscriptItem {
        seq,
        agent: AgentId::new("agt_1"),
        ts_ms: 1_000 + seq,
        kind: TranscriptKind::ToolCall {
            call_id: CallId::new(format!("call_{seq}")),
            name: name.to_owned(),
            title: title.to_owned(),
            intent: None,
            status: ToolStatus::Ok,
            preview: String::new(),
            diff: None,
            duration_ms: Some(12),
            task: None,
        },
    }
}

fn msg_item(seq: u64, text: &str) -> TranscriptItem {
    TranscriptItem {
        seq,
        agent: AgentId::new("agt_1"),
        ts_ms: 1_000 + seq,
        kind: TranscriptKind::Assistant {
            text: text.to_owned(),
            complete: true,
        },
    }
}

#[test]
fn build_peek_entries_groups_consecutive_explorations_and_keeps_last_n() {
    let items = vec![
        tool_item(1, "grep", "grep fn register"),
        tool_item(2, "read", "read crates/pled-harness-config/src/registry.rs"),
        msg_item(3, "Found 41 keys."),
        tool_item(4, "bash", "bash cargo test -p pled-harness-config"),
        msg_item(5, "All tests passed."),
    ];

    let (entries, omitted) = build_peek_entries(&items, 2);
    assert_eq!(omitted, 2);
    assert_eq!(entries.len(), 2);
    assert!(matches!(entries[0], PeekEntry::Tool(_)));
    assert!(matches!(entries[1], PeekEntry::Message { .. }));

    let (all_entries, none_omitted) = build_peek_entries(&items, 10);
    assert_eq!(none_omitted, 0);
    assert_eq!(all_entries.len(), 4);
    assert!(matches!(all_entries[0], PeekEntry::ToolGroup(_)));
}

#[test]
fn upsert_and_replace_transcript_detect_real_changes_only() {
    let mut transcript = vec![msg_item(1, "hello")];

    // Identical item returns false (no re-render needed).
    assert!(!upsert_transcript_item(
        &mut transcript,
        msg_item(1, "hello")
    ));

    // Updated content for same seq returns true.
    assert!(upsert_transcript_item(
        &mut transcript,
        msg_item(1, "hello world")
    ));
    assert_eq!(transcript.len(), 1);

    // Out-of-order insertion keeps seq sorted.
    assert!(upsert_transcript_item(
        &mut transcript,
        msg_item(3, "third")
    ));
    assert!(upsert_transcript_item(
        &mut transcript,
        msg_item(2, "second")
    ));
    assert_eq!(
        transcript.iter().map(|i| i.seq).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );

    // Replacing with identical vec returns false.
    let copy = transcript.clone();
    assert!(!set_transcript_if_changed(&mut transcript, copy));
}

#[test]
fn agent_peek_data_computes_elapsed_from_now_ms() {
    let info = sample_agent(AgentStatus::RunningTool);
    let data = AgentPeekData::new(info, "Check config keys")
        .now_ms(49_000)
        .cost_usd(0.02);
    assert_eq!(data.elapsed_ms, 48_000);
    assert_eq!(data.cost_usd, Some(0.02));
    assert_eq!(agent_status_label(AgentStatus::RunningTool), "running");
}
