//! What the turn loop does once a model step has settled: the context economy's
//! decision (`crate::economy`), which also enforces the hard ceilings. It reads the
//! provider's own count of the last request, so it is the same after a step with tool
//! calls and after the final one without.

use std::sync::Arc;

use pled_harness_types::ModelRoute;

use crate::agent::Agent;
use crate::session::Session;

/// Cut, compact or keep, by the economy's decision for the route that served the step.
///
/// Called after EVERY step: a final step without tool calls that crossed a ceiling
/// must not leave the next turn's first request to overflow the window. The history
/// must be closed (every `tool_use` answered) — the caller's job. `provider_id`/`model`
/// are what actually served the step (a fallback may have). A failed compaction is
/// logged and the turn goes on.
pub(super) async fn compact_if_due(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    provider_id: &str,
    model: &str,
    cancel: &tokio_util::sync::CancellationToken,
) {
    crate::economy::after_step(session, agent, &ModelRoute::new(provider_id, model), cancel).await;
}
