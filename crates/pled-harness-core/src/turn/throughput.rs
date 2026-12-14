//! What one finished model request leaves behind besides its message: its
//! output speed (sent to clients, folded into the model's persisted mean) and
//! a chance to refresh the provider's subscription usage windows.

use std::sync::Arc;

use pled_harness_provider::Provider;
use pled_harness_types::throughput::tokens_per_sec;
use pled_harness_types::{Event, ModelRoute};

use crate::agent::Agent;
use crate::session::Session;

/// `output_tokens` is the provider's real count; `output_ms` the streaming
/// time without the wait for the first token (`StreamOutcome::output_ms`).
pub(crate) fn after_request(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    route: &ModelRoute,
    provider: &Arc<dyn Provider>,
    output_tokens: u64,
    output_ms: Option<u64>,
) {
    if let Some(stream_ms) = output_ms {
        report(session, agent, route, output_tokens, stream_ms);
    }
    let events = session.events.clone();
    crate::limits::spawn_refresh(
        &route.provider,
        Arc::clone(provider),
        crate::limits::AFTER_REQUEST_INTERVAL,
        move |event| {
            events.emit(event);
        },
    );
}

/// One request's speed: sent to clients (`Event::RequestThroughput`) and, when
/// long enough to time, folded into the model's persisted mean.
pub(crate) fn report(
    session: &Session,
    agent: &Agent,
    route: &ModelRoute,
    output_tokens: u64,
    stream_ms: u64,
) {
    session.events.emit(Event::RequestThroughput {
        agent: agent.id(),
        output_tokens,
        stream_ms,
    });
    if let Some(tps) = tokens_per_sec(output_tokens, stream_ms) {
        record(session, route, tps);
    }
}

/// Folds the sample into the store's per-model mean and mirrors the new mean
/// into the registry, off the turn's path.
fn record(session: &Session, route: &ModelRoute, tps: f32) {
    let store = session.store.clone();
    let providers = Arc::clone(&session.providers);
    let route = route.clone();
    tokio::spawn(async move {
        match store
            .record_model_throughput(&route.provider, &route.model, f64::from(tps))
            .await
        {
            Ok(Some(row)) => {
                providers
                    .measured_speeds()
                    .set(&row.provider, &row.model, row.tps as f32);
            }
            Ok(None) => {}
            Err(err) => log::warn!("recording the speed of {route}: {err}"),
        }
    });
}
