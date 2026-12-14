use pled_harness_provider::mock::MockResponse;
use pled_harness_types::{CallId, Config, ContentBlock, Message, ModelTier, PromptVariant, Role};

use super::*;
use crate::compaction::{STUB_PREFIX, compaction_tests::SUMMARY};
use crate::session::session_tests::setup_test_session_with;

/// Every tier on the freehand profile, whatever tier the mock is rated into.
fn freehand(config: &mut Config) {
    for tier in ModelTier::ALL {
        config.profiles.tier_mut(tier).prompt = Some(PromptVariant::Freehand);
    }
}

fn call(id: &str) -> Message {
    Message::new(
        Role::Assistant,
        vec![ContentBlock::ToolUse {
            id: CallId::new(id),
            name: "bash".to_string(),
            input: serde_json::json!({"command": "cat big.log"}),
        }],
    )
}

fn result_is_stubbed(agent: &Agent, id: &str) -> bool {
    let hist = agent.history.lock().unwrap();
    hist.for_model().iter().any(|message| {
        message.content.iter().any(|block| match block {
            ContentBlock::ToolResult {
                call_id, content, ..
            } => call_id.as_str() == id && content.starts_with(STUB_PREFIX),
            _ => false,
        })
    })
}

#[tokio::test]
async fn marked_results_become_stubs_when_the_step_ends_without_pricing() {
    let (core, _mock, _tmp, id) = setup_test_session_with(freehand).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    assert!(crate::economy::is_freehand(&session, &agent));
    {
        let mut hist = agent.history.lock().unwrap();
        for call_id in ["a", "b"] {
            hist.push(call(call_id));
            hist.push(Message::tool_result(
                CallId::new(call_id),
                "log line\n".repeat(400),
                false,
            ));
        }
    }
    let generation = agent.compaction_generation();
    agent.economy.lock(generation).mark([CallId::new("a")]);

    super::super::evaluate::after_step(&session, &agent, &agent.info().model).await;

    assert!(result_is_stubbed(&agent, "a"), "the marked result is cut");
    assert!(!result_is_stubbed(&agent, "b"), "the unmarked one stays");
    assert!(agent.economy.lock(generation).marks.is_empty());
    assert_eq!(
        agent.compaction_generation(),
        generation,
        "nothing compacts"
    );
}

#[tokio::test]
async fn a_compaction_the_model_asked_for_runs_when_the_step_ends() {
    let (core, mock, _tmp, id) = setup_test_session_with(freehand).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    for i in 0..8 {
        let message = Message::user(format!("old {i} {}", "x".repeat(1500)));
        crate::turn::persist_history_message(&session, &agent, message)
            .await
            .unwrap();
    }
    let generation = agent.compaction_generation();

    // Not asked for: a long history alone compacts nothing.
    super::super::evaluate::after_step(&session, &agent, &agent.info().model).await;
    assert_eq!(agent.compaction_generation(), generation);
    assert!(mock.requests().is_empty());

    agent.economy.lock(generation).phase = Phase::Requested;
    mock.push(MockResponse::Text(SUMMARY.into()));
    super::super::evaluate::after_step(&session, &agent, &agent.info().model).await;
    assert_eq!(agent.compaction_generation(), generation + 1);
}

#[tokio::test]
async fn the_default_profile_does_not_take_this_path() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    assert!(!crate::economy::is_freehand(&session, &agent));
}
