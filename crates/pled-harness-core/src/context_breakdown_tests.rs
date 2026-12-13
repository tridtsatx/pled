//! `Request::ContextBreakdown` / `Request::PruneContext`, driven through
//! `Core::handle` on the harness of `core_tests` (declared there).

use super::*;
use pled_harness_types::{CallId, ContentBlock, ContextBreakdown, Message, Role};
use serde_json::json;

fn tool_pair(name: &str, input: serde_json::Value, result: &str) -> (CallId, [Message; 2]) {
    let id = CallId::generate();
    (
        id.clone(),
        [
            Message::new(
                Role::Assistant,
                vec![ContentBlock::ToolUse {
                    id: id.clone(),
                    name: name.into(),
                    input,
                }],
            ),
            Message::tool_result(id, result, false),
        ],
    )
}

async fn breakdown_of(h: &Harness, id: &SessionId) -> ContextBreakdown {
    match h.core.handle(id, Request::ContextBreakdown).await {
        Reply::ContextBreakdown { breakdown } => *breakdown,
        other => panic!("expected a breakdown, got {other:?}"),
    }
}

/// A session whose history holds a stale read (the file is edited right after).
async fn stale_session(h: &Harness) -> (SessionId, Arc<crate::session::Session>, CallId) {
    let id = h.open().await;
    let session = h.core.session(&id).unwrap();
    session.meta.write().unwrap().name = Some("breakdown".into());
    let (stale, read) = tool_pair("read", json!({"path": "a.rs"}), &"old line\n".repeat(200));
    let (_, edit) = tool_pair("edit", json!({"path": "a.rs"}), "edited");
    let agent = session.main_agent().unwrap();
    {
        let mut hist = agent.history.lock().unwrap();
        hist.push(Message::user("fix a.rs"));
        for message in read.into_iter().chain(edit) {
            hist.push(message);
        }
    }
    (id, session, stale)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_breakdown_lists_the_prompt_and_marks_the_stale_read() {
    let h = Harness::new().await;
    let (id, _session, stale) = stale_session(&h).await;
    let breakdown = breakdown_of(&h, &id).await;
    assert!(breakdown.items.iter().any(|i| i.id == "system"));
    assert!(breakdown.items.iter().any(|i| i.id == "tools"));
    let read = breakdown
        .items
        .iter()
        .find(|i| i.id == format!("t:{stale}"))
        .expect("the read is an item");
    assert!(read.mark.as_deref().is_some_and(|m| m.starts_with("Stale")));
    assert!(
        read.tokens >= 400,
        "the 1800 chars of the result count: {}",
        read.tokens
    );
    assert_eq!(breakdown.pruned_items, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn prune_stubs_the_marked_result_unless_kept_and_shrinks_the_history() {
    let h = Harness::new().await;
    let (id, session, stale) = stale_session(&h).await;
    let before = breakdown_of(&h, &id).await;

    // Kept: nothing to prune, nothing changes.
    let kept = h
        .core
        .handle(
            &id,
            Request::PruneContext {
                keep: vec![format!("t:{stale}")],
            },
        )
        .await;
    assert_eq!(
        kept,
        Reply::ContextPruned {
            items: 0,
            tokens: 0
        }
    );

    let reply = h
        .core
        .handle(&id, Request::PruneContext { keep: Vec::new() })
        .await;
    let Reply::ContextPruned { items, tokens } = reply else {
        panic!("expected ContextPruned, got {reply:?}");
    };
    assert_eq!(items, 1);
    assert!(tokens > 300, "freed {tokens}");

    let after = breakdown_of(&h, &id).await;
    assert_eq!(after.pruned_items, 1);
    assert!(after.total_tokens < before.total_tokens);
    let read = after
        .items
        .iter()
        .find(|i| i.id == format!("t:{stale}"))
        .unwrap();
    assert_eq!(read.mark, None, "a stub is not marked again");
    assert_eq!(read.note.as_deref(), Some("pruned"));

    // The pair is intact: the call and its result both stay.
    let main = session.main_agent().unwrap();
    let hist = main.history.lock().unwrap();
    assert_eq!(hist.messages.len(), 5);
    assert_eq!(hist.wire_len, 0, "the cache prefix is forgotten");
}
