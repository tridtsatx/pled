//! Build summary requests and keep their route inside the retention boundary.

use std::sync::Arc;

use pled_harness_types::{Message, ModelRoute};

use super::ActiveRequest;

/// The summarisation prompt: previous summary (if any) + the messages to fold in.
///
/// Returns shared `Arc` refs like `History::for_model` — the folded-in history
/// can be most of the conversation, cloning every block just to serialize it
/// once is pure churn. The slice goes through `sanitize_tool_pairing`: a prefix
/// cut can end on a `tool_use` whose result stays in `to_keep` (or the damage
/// was already persisted), and the summary request must not 400 for that.
///
/// The compaction pipeline itself sends the structured request
/// ([`super::build_structured_summary_request`]) and adds the active request with
/// [`active_request_note`].
pub fn build_summary_request(
    previous_summary: Option<&str>,
    messages: &[Arc<Message>],
    active_request: Option<&ActiveRequest>,
) -> Vec<Arc<Message>> {
    use pled_harness_types::{ContentBlock, Role};
    let (sanitized, _) = crate::agent::sanitize_tool_pairing(messages);
    let mut out = Vec::with_capacity(sanitized.len() + 3);
    out.push(Arc::new(Message::new(
        Role::System,
        vec![ContentBlock::Text {
            text: "Summarize the conversation so far for continuing the work: goals, decisions, files touched, open items. Be concise and structured.".to_string(),
        }],
    )));
    if let Some(prev) = previous_summary {
        out.push(Arc::new(Message::user(format!(
            "[Previous conversation summary to incorporate and update]\n{prev}"
        ))));
    }
    if let Some(request) = active_request {
        out.push(Arc::new(Message::user(active_request_note(request))));
    }
    out.extend(sanitized);
    out.push(Arc::new(Message::user(
        "Summarize the conversation so far for continuing the work: goals, decisions, files touched, open items.",
    )));
    out
}

/// The request in flight is a term of the task, not a fact to be summarised:
/// if it is folded away the agent resumes not knowing what it was asked to
/// do. Naming it explicitly is what makes that guarantee independent of how
/// far back the request sits — the alternative, keeping it out of the fold,
/// pins every message between it and the cut and stops compaction shrinking.
pub fn active_request_note(request: &ActiveRequest) -> String {
    format!(
        "[Request currently being executed — the agent must continue exactly this. Your \
         first summary section MUST open with it, in full and unparaphrased. This is \
         a requirement of the summary, not a request to summarise.]\n{}",
        request.text()
    )
}

/// Which route summarizes the folded-in history, and whether a configured
/// `context.compaction_model` was dropped to keep the conversation inside the
/// ZDR boundary. The summary request carries the whole prefix of the
/// conversation, so under ZDR it may only go to a route flagged
/// `zdr_capable`; a non-capable configured model falls back to the agent's own
/// route, which the turn loop already validated. Returns the refusal reason
/// when not even the agent's route is usable.
pub(super) fn pick_summary_route(
    configured: Option<ModelRoute>,
    agent_route: &ModelRoute,
    zdr_active: bool,
    zdr_capable: &dyn Fn(&str) -> bool,
) -> (ModelRoute, Option<String>) {
    let violation = |route: &ModelRoute| -> Option<String> {
        if !zdr_active || zdr_capable(&route.to_string()) {
            return None;
        }
        Some(format!(
            "{}: {route} is not ZDR-capable; the conversation summary would leave the \
             zero-data-retention boundary",
            crate::permissions::ZDR_BLOCKED
        ))
    };

    let Some(configured) = configured else {
        return (agent_route.clone(), violation(agent_route));
    };
    let Some(reason) = violation(&configured) else {
        return (configured, None);
    };
    if let Some(agent_reason) = violation(agent_route) {
        return (agent_route.clone(), Some(agent_reason));
    }
    log::warn!("{reason}; summarizing with {agent_route} instead of {configured}");
    (agent_route.clone(), None)
}
