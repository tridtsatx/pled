use pled_harness_types::ids::AgentId;
use pled_harness_types::{AgentInfo, AgentKind, AgentStatus, Effort, ModelRoute};

use super::*;

fn agent(id: &str, name: &str, kind: AgentKind, status: AgentStatus) -> AgentInfo {
    AgentInfo {
        id: if id == "main" {
            AgentId::main()
        } else {
            AgentId::new(id)
        },
        name: name.to_owned(),
        kind,
        status,
        activity: None,
        started_at_ms: 0,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("devin", "swe"),
        effort: Effort::Medium,
        parent: None,
        summary: None,
        error: None,
    }
}

#[test]
fn the_sidekick_is_titled_by_role_and_others_by_name() {
    let side = agent("a1", "sidekick", AgentKind::Sub, AgentStatus::Thinking);
    let other = agent("a2", "explorer", AgentKind::Sub, AgentStatus::Thinking);
    assert_eq!(card_title(&side), "Sidekick");
    assert_eq!(card_title(&other), "explorer");
}

#[test]
fn the_sidekick_sits_right_after_the_main_agent() {
    let agents = vec![
        agent("a2", "explorer", AgentKind::Sub, AgentStatus::Finished),
        agent("main", "main", AgentKind::Main, AgentStatus::Thinking),
        agent("a1", "sidekick", AgentKind::Sub, AgentStatus::Failed),
        agent("a3", "sidekick", AgentKind::Sub, AgentStatus::Thinking),
        agent("a4", "reviewer", AgentKind::Sub, AgentStatus::Finished),
    ];
    let order: Vec<&str> = ordered_agents(&agents)
        .iter()
        .map(|a| a.id.as_str())
        .collect();
    assert_eq!(order, ["main", "a1", "a3", "a2", "a4"]);
}

#[test]
fn status_words_follow_the_agent_state() {
    let mut a = agent("a1", "sidekick", AgentKind::Sub, AgentStatus::WaitingParent);
    assert_eq!(sidekick_status(&a).as_deref(), Some("asking the lead"));
    a.status = AgentStatus::Thinking;
    assert_eq!(sidekick_status(&a).as_deref(), Some("working"));
    a.activity = Some("Reading foo.rs".to_owned());
    assert_eq!(sidekick_status(&a).as_deref(), Some("Reading foo.rs"));
    a.status = AgentStatus::Failed;
    a.activity = None;
    assert_eq!(sidekick_status(&a), None);
}

#[test]
fn the_line_names_the_model_then_the_status() {
    let a = agent("a1", "sidekick", AgentKind::Sub, AgentStatus::WaitingParent);
    let model = format_composer_model_label(Some(&a.model), &[]);
    assert_eq!(sidekick_line(&a, &[]), format!("{model} · asking the lead"));
    let done = agent("a1", "sidekick", AgentKind::Sub, AgentStatus::Finished);
    assert_eq!(sidekick_line(&done, &[]), model);
}
