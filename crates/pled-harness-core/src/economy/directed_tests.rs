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

    super::super::evaluate::after_step(
        &session,
        &agent,
        &agent.info().model,
        &tokio_util::sync::CancellationToken::new(),
    )
    .await;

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
    super::super::evaluate::after_step(
        &session,
        &agent,
        &agent.info().model,
        &tokio_util::sync::CancellationToken::new(),
    )
    .await;
    assert_eq!(agent.compaction_generation(), generation);
    assert!(mock.requests().is_empty());

    agent.economy.lock(generation).phase = Phase::Requested;
    mock.push(MockResponse::Text(SUMMARY.into()));
    super::super::evaluate::after_step(
        &session,
        &agent,
        &agent.info().model,
        &tokio_util::sync::CancellationToken::new(),
    )
    .await;
    assert_eq!(agent.compaction_generation(), generation + 1);
}

/// `/compact` folds a one-message prefix (and pays for the summary); the model's own
/// `context compact` does not, as an economy compaction would not.
#[tokio::test]
async fn a_compaction_the_model_asked_for_skips_a_span_too_small_to_shrink() {
    let (core, mock, _tmp, id) = setup_test_session_with(freehand).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let mut texts = vec!["old".to_string()];
    texts.extend((1..7).map(|i| format!("recent {i} {}", "x".repeat(1500))));
    for text in texts {
        crate::turn::persist_history_message(&session, &agent, Message::user(text))
            .await
            .unwrap();
    }
    let generation = agent.compaction_generation();

    agent.economy.lock(generation).phase = Phase::Requested;
    super::super::evaluate::after_step(
        &session,
        &agent,
        &agent.info().model,
        &tokio_util::sync::CancellationToken::new(),
    )
    .await;
    assert_eq!(
        agent.compaction_generation(),
        generation,
        "no gain, no fold"
    );
    assert!(mock.requests().is_empty(), "no summary was paid for");

    mock.push(MockResponse::Text(SUMMARY.into()));
    assert!(crate::compaction::compact(&session, &agent).await.unwrap());
    assert_eq!(
        agent.compaction_generation(),
        generation + 1,
        "the user's /compact folds the same history"
    );
}

/// A provider that takes `input + max_tokens` over the window never refuses the request
/// (the overflow path stays silent) and cuts the reply instead: fold before that.
#[tokio::test]
async fn a_prompt_that_leaves_no_room_for_the_reply_folds_when_the_step_ends() {
    let (core, mock, _tmp, id) = setup_test_session_with(freehand).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let route = agent.info().model;
    let window = crate::compaction::context_window(&session, &route);
    let room = crate::compaction::REPLY_RESERVE_TOKENS;
    // Ten messages together a little past `window - room`, chars/4 tokens each.
    let chars = ((window - room) as usize + 2_000) * 4 / 10;
    for i in 0..10 {
        let message = Message::user(format!("{i} {}", "x".repeat(chars)));
        crate::turn::persist_history_message(&session, &agent, message)
            .await
            .unwrap();
    }
    let generation = agent.compaction_generation();

    mock.push(MockResponse::Text(SUMMARY.into()));
    super::super::evaluate::after_step(
        &session,
        &agent,
        &route,
        &tokio_util::sync::CancellationToken::new(),
    )
    .await;
    assert_eq!(agent.compaction_generation(), generation + 1);
}

/// How many messages a `/compact` leaves after the summary, with a ceiling set far below
/// what the history weighs.
async fn rows_left_by_slash_compact(prompt_freehand: bool) -> usize {
    let (core, mock, _tmp, id) = setup_test_session_with(|config| {
        config.context.compaction_threshold = Some(0.05);
        if prompt_freehand {
            freehand(config);
        }
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    assert_eq!(
        crate::economy::is_freehand(&session, &agent),
        prompt_freehand
    );
    for i in 0..10 {
        let message = Message::user(format!("{i} {}", "x".repeat(3000)));
        crate::turn::persist_history_message(&session, &agent, message)
            .await
            .unwrap();
    }
    mock.push(MockResponse::Text(SUMMARY.into()));
    assert!(crate::compaction::compact(&session, &agent).await.unwrap());
    agent.history.lock().unwrap().rows().len()
}

/// The ceiling settings do not apply to freehand: only the window limits what is kept.
#[tokio::test]
async fn freehand_compaction_ignores_the_configured_ceiling() {
    let ceiling = rows_left_by_slash_compact(false).await;
    let freehand = rows_left_by_slash_compact(true).await;
    assert!(
        freehand > ceiling,
        "freehand keeps {freehand} rows, the ceiling profile {ceiling}"
    );
}

#[test]
fn the_reply_room_is_the_larger_of_the_last_reply_and_the_reserve() {
    use crate::compaction::{REPLY_RESERVE_TOKENS, reply_room_threshold};
    let window = 100_000;
    let fraction = |last_output| reply_room_threshold(window, last_output);
    let tokens = |fraction: f32| (window as f32 * fraction) as u32;
    // f32 rounding: within a token.
    assert!(tokens(fraction(0)).abs_diff(window - REPLY_RESERVE_TOKENS) <= 8);
    assert!(tokens(fraction(16_000)).abs_diff(window - 16_000) <= 8);
    assert_eq!(reply_room_threshold(0, 0), 1.0);
}

#[tokio::test]
async fn the_default_profile_does_not_take_this_path() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    assert!(!crate::economy::is_freehand(&session, &agent));
}
