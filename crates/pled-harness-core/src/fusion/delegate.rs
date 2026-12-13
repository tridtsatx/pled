//! `delegate`: the lead hands the sidekick work. One call, three meanings the
//! lead never has to tell apart — start the sidekick, continue it, answer its
//! question — because `agent send` already does the last two.

use std::sync::Arc;

use pled_harness_tools::{AgentSpec, ToolError};
use pled_harness_types::{Effort, SIDEKICK_NAME};

use super::{brief, team};
use crate::agent::Agent;
use crate::rpc::Consent;
use crate::session::Session;

/// What the lead is told when delegation is paused (see `rules::Handover::TakeOver`).
const PAUSED: &str = "Delegation is paused: the sidekick failed repeatedly. Do the work \
     yourself until the user's next message.";

/// The most reasoning effort a sidekick starts with. The lead plans with the
/// session's effort; a sidekick that implements narrow subtasks gains little
/// from the same budget and costs a lot.
const SIDEKICK_EFFORT: Effort = Effort::Medium;

pub(crate) async fn delegate(
    session: &Arc<Session>,
    lead: &Arc<Agent>,
    task: &str,
) -> Result<String, ToolError> {
    if !lead.id().is_main() {
        return Err(ToolError::invalid("only the lead can delegate"));
    }
    let pick = session
        .fusion_pick()
        .ok_or_else(|| ToolError::invalid("Fusion is not active in this session"))?;
    let task = task.trim();
    let len = task.chars().count();
    if len == 0 {
        return Err(ToolError::invalid("task is required"));
    }
    if len > brief::TASK_CAP_CHARS {
        return Err(ToolError::invalid(format!(
            "task is {len} characters; the limit is {}. Hand over one narrow subtask.",
            brief::TASK_CAP_CHARS
        )));
    }
    // A sidekick blocked on a question is answered even while delegation is
    // paused: the pause refuses new work, not the reply to a pending question.
    let sidekick = team::find_sidekick(session);
    let answering = sidekick
        .as_ref()
        .is_some_and(|agent| agent.mailbox.has_open_question());
    if !answering && !session.fusion_team.delegation_open() {
        return Err(ToolError::failed(PAUSED));
    }
    if let Some(sidekick) = sidekick {
        let id = sidekick.id();
        let outcome = crate::rpc::send(session, lead, &id, task, Consent::Absent).await?;
        return Ok(outcome.describe(&id));
    }
    if session.zdr_active() {
        return Err(ToolError::Denied(
            "Fusion needs a subagent, which zero-data-retention disables".into(),
        ));
    }
    let effort = std::cmp::min_by_key(session.meta().effort, SIDEKICK_EFFORT, |e| e.rank());
    let id = session
        .spawn_agent(AgentSpec {
            prompt: brief::sidekick_prompt(&pick.lead, task),
            name: Some(SIDEKICK_NAME.to_string()),
            model: Some(pick.sidekick.clone()),
            effort: Some(effort),
            fork: false,
            tools: None,
            exclude_tools: None,
        })
        .await
        .map_err(|error| ToolError::failed(error.to_string()))?;
    Ok(format!(
        "Sidekick {id} ({}) started on the task; its report arrives at your next step.",
        pick.sidekick
    ))
}
