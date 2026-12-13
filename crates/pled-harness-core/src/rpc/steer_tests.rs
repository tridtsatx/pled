//! `Request::SteerAgent` through `Core::handle`: the UI human steering a
//! live descendant. Reuses the `rpc` harness (real core/store/turn loop, no
//! external calls): a scripted orchestrator spawns scripted subagents, then
//! the test drives `Core::handle` exactly as the daemon does.

use std::sync::Arc;

use pled_harness_types::{
    AgentId, AgentMessageDirection, AgentStatus, Reply, Request, TranscriptKind,
};
use serde_json::json;

use super::harness::{Harness, spawn_parked, text, tool, wait_for};

fn steer(agent: &AgentId, text: &str, resume_stopped: bool) -> Request {
    Request::SteerAgent {
        agent: agent.clone(),
        text: text.into(),
        resume_stopped,
    }
}

fn steer_ok(reply: Reply) {
    assert_eq!(reply, Reply::Ok, "{reply:?}");
}

fn steer_err(reply: Reply) -> String {
    let Reply::Error { message } = reply else {
        panic!("expected Reply::Error, got {reply:?}");
    };
    message
}

fn steer_texts(agent: &Arc<crate::agent::Agent>) -> Vec<String> {
    let (items, _) = agent.transcript_tail(None, 64);
    items
        .into_iter()
        .filter_map(|item| match item.kind {
            TranscriptKind::AgentMessage {
                direction: AgentMessageDirection::ToSubagent,
                text,
                ..
            } => Some(text),
            _ => None,
        })
        .collect()
}

fn session_of(h: &Harness) -> pled_harness_types::SessionId {
    h.session.id.clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn steer_delivers_to_target_only_not_main_or_sibling() {
    let h = Harness::new().await;
    // A spawns, then a direct second spawn: both are live children of main.
    let gate = spawn_parked(&h, text("a parked")).await;
    h.provider.script(true, vec![text("b parked")]);
    let sibling = h
        .session
        .spawn_agent(pled_harness_tools::AgentSpec {
            name: Some("b".into()),
            prompt: "work-b".into(),
            tools: None,
            exclude_tools: None,
            fork: false,
            model: None,
            effort: None,
        })
        .await
        .unwrap();
    wait_for("two subagents", || h.subs().len() == 2).await;
    let target = h
        .subs()
        .into_iter()
        .find(|s| s.id() != sibling)
        .expect("first")
        .id();
    let session_id = session_of(&h);
    let reply = h
        .core
        .handle(&session_id, steer(&target, "focus the edge case", false))
        .await;
    steer_ok(reply);

    // The target's transcript carries the steer; the sibling does not.
    // The parent keeps the matching exchange leg (route::post writes both).
    let main = h.main();
    wait_for("steer posted to target", || {
        steer_texts(&h.session.agent(&target).unwrap())
            .iter()
            .any(|t| t.contains("focus the edge case"))
    })
    .await;
    assert!(
        steer_texts(&h.session.agent(&sibling).unwrap())
            .iter()
            .all(|t| !t.contains("focus the edge case")),
        "sibling must not see the steer"
    );
    assert!(
        steer_texts(&main)
            .iter()
            .any(|t| t.contains("focus the edge case")),
        "parent keeps the exchange leg"
    );
    gate.add_permits(2);
    h.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn steer_rejects_main_unknown_and_cross_session() {
    let h = Harness::new().await;
    let gate = spawn_parked(&h, text("report")).await;
    let session_id = session_of(&h);
    let sub = h.sub();

    let message = steer_err(
        h.core
            .handle(&session_id, steer(&AgentId::main(), "hi", false))
            .await,
    );
    assert!(message.contains("UserMessage"), "{message}");

    let message = steer_err(
        h.core
            .handle(
                &session_id,
                steer(&AgentId::new("agt_missing"), "hi", false),
            )
            .await,
    );
    assert!(message.contains("not found"), "{message}");

    // Cross-session: an agent id from another session is unknown here.
    let other = Harness::new().await;
    let other_gate = spawn_parked(&other, text("other report")).await;
    let foreign = other.sub().id();
    let message = steer_err(
        h.core
            .handle(&session_id, steer(&foreign, "hi", false))
            .await,
    );
    assert!(message.contains("not found"), "{message}");

    // Sibling posing as parent is still rejected by `rpc::send` parent check.
    let err = crate::rpc::send(
        &h.session,
        &sub,
        &sub.id(),
        "hi",
        crate::rpc::Consent::Absent,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("not your subagent"), "{err}");

    gate.add_permits(1);
    other_gate.add_permits(1);
    h.core.shutdown().await;
    other.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn steer_keeps_a_user_stopped_child_stopped_without_consent() {
    let h = Harness::new().await;
    let _gate = spawn_parked(&h, text("partial")).await;
    let sub = h.sub();
    h.session.stop_agent(&sub.id()).await.unwrap();
    wait_for("the stop", || !sub.is_running()).await;
    let session_id = session_of(&h);

    let message = steer_err(
        h.core
            .handle(&session_id, steer(&sub.id(), "go on", false))
            .await,
    );
    assert!(message.contains("stopped by the user"), "{message}");
    assert_eq!(sub.status(), AgentStatus::Stopped);
    assert!(
        steer_texts(&sub).iter().all(|t| !t.contains("go on")),
        "a refused steer must not land in the child transcript"
    );
    h.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn steer_with_resume_stopped_true_resumes_a_user_stopped_child() {
    let h = Harness::new().await;
    let gate = spawn_parked(&h, text("partial")).await;
    let sub = h.sub();
    h.session.stop_agent(&sub.id()).await.unwrap();
    wait_for("the stop", || !sub.is_running()).await;
    h.provider.script(true, vec![text("resumed work")]);
    let session_id = session_of(&h);

    let reply = h
        .core
        .handle(&session_id, steer(&sub.id(), "go on", true))
        .await;
    steer_ok(reply);
    wait_for("the resumed turn", || {
        h.provider
            .seen(true)
            .iter()
            .any(|r| r.contains("<orchestrator_message>\ngo on"))
    })
    .await;
    assert!(
        steer_texts(&sub).iter().any(|t| t.contains("go on")),
        "resumed steer lands in the child transcript"
    );
    gate.add_permits(1);
    h.core.shutdown().await;
}

#[test]
fn steer_rejects_blank_and_oversized_text_at_validate() {
    let blank = Request::SteerAgent {
        agent: AgentId::new("agt_child"),
        text: "   ".into(),
        resume_stopped: false,
    };
    assert_eq!(blank.validate().expect_err("blank").field, "steer text");
    let big = Request::SteerAgent {
        agent: AgentId::new("agt_child"),
        text: "x".repeat(pled_harness_types::PROMPT_MAX_BYTES + 1),
        resume_stopped: false,
    };
    assert_eq!(big.validate().expect_err("big").field, "steer text");
    // Wire default: old clients omit the flag.
    let env: pled_harness_types::Envelope =
        serde_json::from_str(r#"{"id":1,"type":"steer_agent","agent":"agt_1","text":"hi"}"#)
            .expect("old steer parses");
    assert_eq!(
        env.req,
        Request::SteerAgent {
            agent: AgentId::new("agt_1"),
            text: "hi".into(),
            resume_stopped: false,
        }
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn steer_dispatch_rejects_blank_and_oversized_text() {
    let h = Harness::new().await;
    let gate = spawn_parked(&h, text("report")).await;
    let session_id = session_of(&h);
    let sub = h.sub();
    // Blank through `Core::handle` (not `Request::validate`): no empty
    let message = steer_err(
        h.core
            .handle(&session_id, steer(&sub.id(), "   ", false))
            .await,
    );
    assert!(message.contains("blank"), "{message}");
    assert!(
        steer_texts(&sub).iter().all(|t| !t.is_empty()),
        "blank steer must not land in the child transcript"
    );
    // Oversized: refused at the real 8K message cap, never silently
    // truncated by the send path. Multi-byte chars count as chars, not bytes.
    let big = "x".repeat(pled_harness_types::AGENT_MESSAGE_CAP_CHARS + 1);
    let message = steer_err(
        h.core
            .handle(&session_id, steer(&sub.id(), &big, false))
            .await,
    );
    assert!(message.contains("over the limit"), "{message}");
    let wide = "é".repeat(pled_harness_types::AGENT_MESSAGE_CAP_CHARS + 1);
    assert!(wide.len() > pled_harness_types::AGENT_MESSAGE_CAP_CHARS);
    let message = steer_err(
        h.core
            .handle(&session_id, steer(&sub.id(), &wide, false))
            .await,
    );
    assert!(message.contains("over the limit"), "{message}");
    assert!(
        steer_texts(&sub)
            .iter()
            .all(|t| t.chars().count() <= pled_harness_types::AGENT_MESSAGE_CAP_CHARS),
        "oversized steer must not land truncated"
    );
    gate.add_permits(1);
    h.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn steer_queue_full_surfaces_instead_of_ok() {
    use crate::rpc::mailbox::MAX_QUEUED_PARENT_MESSAGES;
    // Park the subagent mid-turn so `send` queues; fill the parent-message
    // queue to the cap, then the steer through `Core::handle` must refuse.
    let h = Harness::new().await;
    let gate = spawn_parked(&h, tool("gate", json!({}))).await;
    let sub = h.sub();
    let main = h.main();
    for i in 0..MAX_QUEUED_PARENT_MESSAGES {
        crate::rpc::send(
            &h.session,
            &main,
            &sub.id(),
            &format!("fill {i}"),
            crate::rpc::Consent::Absent,
        )
        .await
        .unwrap();
    }
    let session_id = session_of(&h);
    let message = steer_err(
        h.core
            .handle(&session_id, steer(&sub.id(), "one too many", false))
            .await,
    );
    assert!(message.contains("unread"), "{message}");
    h.gate.release.add_permits(64);
    gate.add_permits(1);
    h.core.shutdown().await;
}
