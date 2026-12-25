use pled_harness_tools::ToolRegistry;
use pled_harness_types::{AgentId, AgentInfo, AgentKind, AgentStatus, Message, ModelRoute, Usage};

use crate::agent::{Agent, History};

fn agent_with_history(text: &str) -> Agent {
    let id = AgentId::main();
    let info = AgentInfo {
        id: id.clone(),
        name: "main".into(),
        kind: AgentKind::Main,
        status: AgentStatus::Idle,
        activity: None,
        started_at_ms: 0,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("provider", "model"),
        effort: pled_harness_types::Effort::Low,
        parent: None,
        summary: None,
        error: None,
    };
    let mut history = History::default();
    history.push(Message::user(text));
    Agent::new(id, info, history, ToolRegistry::new(), 50, None)
}

fn estimate(agent: &Agent) -> u32 {
    agent.history.lock().unwrap().estimated_tokens
}

fn reported(input_tokens: u64, output_tokens: u64) -> Usage {
    Usage {
        input_tokens,
        output_tokens,
        ..Usage::default()
    }
}

#[test]
fn the_gauge_is_the_estimate_until_a_request_reports() {
    let agent = agent_with_history("hello there");
    assert!(estimate(&agent) > 0);
    assert_eq!(agent.context_tokens(), estimate(&agent));
    assert_eq!(agent.observed_prompt_tokens(), None);
}

#[test]
fn the_gauge_is_the_reported_prompt_plus_the_reply() {
    let agent = agent_with_history("hello there");
    agent.note_request_usage(&reported(13_584, 400));
    assert_eq!(agent.context_tokens(), 13_984);
    assert_eq!(agent.observed_prompt_tokens(), Some(13_584));
}

#[test]
fn a_compaction_sends_the_gauge_back_to_the_estimate() {
    let agent = agent_with_history("hello there");
    agent.note_request_usage(&reported(13_584, 400));
    agent.note_compacted();
    assert_eq!(agent.context_tokens(), estimate(&agent));
    assert_eq!(agent.observed_prompt_tokens(), None);
    // The next report is current again.
    agent.note_request_usage(&reported(2_000, 10));
    assert_eq!(agent.context_tokens(), 2_010);
}

#[test]
fn a_request_that_reports_no_prompt_clears_the_observation() {
    let agent = agent_with_history("hello there");
    agent.note_request_usage(&reported(13_584, 400));
    agent.note_request_usage(&Usage::default());
    assert_eq!(agent.context_tokens(), estimate(&agent));
}

#[test]
fn observed_prompt_never_drops_below_cached_tokens() {
    let agent = agent_with_history("hello there");
    agent.note_request_usage(&Usage {
        input_tokens: 10_000,
        output_tokens: 400,
        reasoning_tokens: 0,
        cache_read_tokens: 90_000,
        cache_write_tokens: 5_000,
    });
    assert_eq!(agent.observed_prompt_tokens(), Some(95_000));
    assert_eq!(agent.context_tokens(), 95_400);
}
