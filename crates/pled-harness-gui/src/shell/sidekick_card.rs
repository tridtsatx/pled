//! The Fusion sidekick's Activity card: how it is recognised, ordered and worded.
//! Pure, so the rail only draws what this decides.

use pled_harness_app::state::{FusionHalf, is_sidekick};
use pled_harness_i18n::t;
use pled_harness_types::{AgentInfo, AgentStatus, ModelInfo};

use crate::format::format_composer_model_label;

#[cfg(test)]
#[path = "sidekick_card_tests.rs"]
mod sidekick_card_tests;

/// The small tag beside the sidekick's title: the product's name, never translated.
pub(super) const FUSION_TAG: &str = "Fusion";

/// The card title: the sidekick's role name for the sidekick, the agent's own name otherwise.
pub(super) fn card_title(agent: &AgentInfo) -> String {
    if is_sidekick(agent) {
        FusionHalf::Sidekick.label()
    } else {
        agent.name.clone()
    }
}

/// Agents in card order: the main agent, then the sidekick cards (a failed run's
/// card stays above its successor's, as the daemon reports them), then the rest.
pub(super) fn ordered_agents(agents: &[AgentInfo]) -> Vec<&AgentInfo> {
    let mut ordered: Vec<&AgentInfo> = agents.iter().collect();
    // Stable, so every other order is the daemon's.
    ordered.sort_by_key(|agent| match (agent.id.is_main(), is_sidekick(agent)) {
        (true, _) => 0,
        (false, true) => 1,
        (false, false) => 2,
    });
    ordered
}

/// The sidekick's state in words: `asking the lead` while it waits on an
/// `ask_parent` answer, `working` while it runs without a tool line to show,
/// otherwise the card's usual activity text.
pub(super) fn sidekick_status(agent: &AgentInfo) -> Option<String> {
    match agent.status {
        AgentStatus::WaitingParent => Some(t!("shell-sidekick-status-asking")),
        AgentStatus::Thinking | AgentStatus::RunningTool => agent
            .activity
            .clone()
            .or_else(|| Some(t!("shell-sidekick-status-working"))),
        AgentStatus::Idle
        | AgentStatus::WaitingApproval
        | AgentStatus::Finished
        | AgentStatus::Failed
        | AgentStatus::Stopped => agent.activity.clone(),
    }
}

/// The sidekick card's second line: `model · status`.
pub(super) fn sidekick_line(agent: &AgentInfo, models: &[ModelInfo]) -> String {
    let model = format_composer_model_label(Some(&agent.model), models);
    match sidekick_status(agent) {
        Some(status) => format!("{model} · {status}"),
        None => model,
    }
}
