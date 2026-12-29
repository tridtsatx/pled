use pled_harness_types::{ToastLevel, TranscriptItem, TranscriptKind};

use super::super::session_tests::{RequestLog, scripted_session_state, snapshot};
use super::*;

/// The daemon's snapshot after the command: `items` in the transcript.
fn after_command(name: &str, items: Vec<TranscriptItem>) -> SessionSnapshot {
    let ClientEvent::Snapshot { mut snapshot, .. } = snapshot(1, 10) else {
        unreachable!("snapshot() builds a snapshot event")
    };
    snapshot.meta.id = HarnessSessionId::new(format!("ses_{name}"));
    snapshot.transcript = items;
    *snapshot
}

/// Runs `command` on a fake daemon whose snapshot afterwards holds `items`;
/// returns what the client was sent, the stop reason and the daemon's log.
async fn run(
    name: &str,
    command: Command,
    items: Vec<TranscriptItem>,
) -> (Vec<SessionUpdate>, AcpStopReason, RequestLog) {
    let snapshot = after_command(name, items);
    let (session, server, requests) = scripted_session_state(name, move |request| match request {
        Request::GetSnapshot => Some(Reply::Snapshot(snapshot.clone())),
        _ => None,
    })
    .await;
    let (update_tx, mut update_rx) = tokio::sync::mpsc::unbounded_channel();
    let client = AcpClient.v1().on_receive_notification(
        async move |notification: SessionNotification,
                    _connection: ConnectionTo<agent_client_protocol::Agent>| {
            update_tx.send(notification.update).unwrap();
            Ok(())
        },
        agent_client_protocol::on_receive_notification!(),
    );
    let command_session = Arc::clone(&session);
    let stop = agent_client_protocol::Agent
        .v1()
        .connect_with(client, async move |cx| {
            let stop = command_session
                .run_command(command, &AcpSessionId::new("acp_cmd"), &cx)
                .await
                .unwrap();
            tokio::task::yield_now().await;
            Ok(stop)
        })
        .await
        .unwrap();
    drop(session);
    server.await.unwrap();
    let mut updates = Vec::new();
    // Ends when the client handler (the sender) is gone, or after a quiet second.
    while let Ok(Some(update)) =
        tokio::time::timeout(Duration::from_secs(1), update_rx.recv()).await
    {
        updates.push(update);
    }
    (updates, stop, requests)
}

fn texts(updates: &[SessionUpdate]) -> Vec<String> {
    updates
        .iter()
        .filter_map(|update| match update {
            SessionUpdate::AgentMessageChunk(ContentChunk {
                content: ContentBlock::Text(text),
                ..
            }) => Some(text.text.clone()),
            _ => None,
        })
        .collect()
}

fn sent(requests: &RequestLog) -> Vec<&'static str> {
    requests
        .lock()
        .unwrap()
        .iter()
        .map(|request| request.name())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn compact_runs_in_the_daemon_and_shows_its_notice() {
    let notice = TranscriptItem {
        seq: 3,
        agent: AgentId::main(),
        ts_ms: 0,
        kind: TranscriptKind::Notice {
            level: ToastLevel::Info,
            text: "Context compacted (summary): ~900 -> ~90 tokens".into(),
        },
    };
    let (updates, stop, requests) = run("cmd-compact", Command::Compact, vec![notice]).await;
    assert_eq!(stop, AcpStopReason::EndTurn);
    assert_eq!(sent(&requests), ["compact", "get_snapshot"]);
    assert_eq!(
        texts(&updates),
        ["[Info] Context compacted (summary): ~900 -> ~90 tokens\n"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn clear_empties_the_plan_and_confirms() {
    let (updates, stop, requests) = run("cmd-clear", Command::Clear, Vec::new()).await;
    assert_eq!(stop, AcpStopReason::EndTurn);
    assert_eq!(sent(&requests), ["clear_context", "get_snapshot"]);
    assert!(
        updates
            .iter()
            .any(|update| matches!(update, SessionUpdate::Plan(plan) if plan.entries.is_empty()))
    );
    assert_eq!(texts(&updates), [Command::Clear.done_text()]);
}
