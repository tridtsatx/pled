//! One model step may rebuild its request once per kind of recoverable refusal.
//! A successful answer (not a retry or the start of a stream) resets both guards.

use std::sync::Arc;

use pled_harness_provider::{CompletionRequest, Provider, ProviderError};
use pled_harness_types::ModelRoute;
use tokio_util::sync::CancellationToken;

use super::stream::{StreamFailure, StreamOutcome, consume_stream};
use crate::agent::Agent;
use crate::session::Session;

#[derive(Default)]
pub(super) struct Recovery {
    redeemed: bool,
    compacted: bool,
    /// The provider may name a different billing model without changing the route
    /// the next request must use for the cache and reasoning signatures.
    pub(super) reported_model: Option<String>,
    pub(super) emitted: bool,
}

pub(super) enum Attempt {
    Answered(StreamOutcome),
    Retry,
    Interrupted,
    Failed(ProviderError),
}

impl Recovery {
    pub(super) async fn send(
        &mut self,
        session: &Arc<Session>,
        agent: &Arc<Agent>,
        cancel: &CancellationToken,
        provider: &dyn Provider,
        route: &ModelRoute,
        req: CompletionRequest,
    ) -> Attempt {
        let opened = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Attempt::Interrupted,
            res = async {
                crate::economy::note_request(agent, route, &req);
                provider.complete(req).await
            } => res,
        };
        let StreamFailure { error, emitted } = match opened {
            Ok(stream) => {
                match consume_stream(session, agent, cancel, stream, &mut self.reported_model).await
                {
                    Ok(out) => return Attempt::Answered(out),
                    Err(failure) => failure,
                }
            }
            Err(error) => {
                if let ProviderError::UsageLimit { resets_at, .. } = &error
                    && !self.redeemed
                {
                    let lifted = tokio::select! {
                        biased;
                        _ = cancel.cancelled() => return Attempt::Interrupted,
                        lifted = crate::codex_resets::recover_blocked(session, agent, provider, &route.model, *resets_at) => lifted,
                    };
                    if lifted {
                        self.redeemed = true;
                        return Attempt::Retry;
                    }
                }
                StreamFailure {
                    error,
                    emitted: false,
                }
            }
        };
        self.emitted = emitted;
        crate::telemetry::provider_error(&error);
        if let ProviderError::ContextLength(message) = &error
            && !emitted
        {
            let tokens = rejected_prompt(agent);
            let limit = stated_limit(message).or_else(|| {
                // A byte-size 413 says nothing about tokens. Nor can an estimate
                // below the reply reserve give the economy a usable window.
                (!self.compacted
                    && tokens > crate::compaction::REPLY_RESERVE_TOKENS
                    && !message.contains("request_too_large")
                    && !message.contains("maximum size"))
                .then_some(tokens)
            });
            if let Some(limit) = limit
                && limit < crate::compaction::context_window(session, route)
            {
                session.providers.limit_context_window(route, limit);
                session.publish_context_window();
            }
            if !self.compacted {
                match crate::compaction::compact_overflow(session, agent, route, tokens, cancel)
                    .await
                {
                    Ok(true) => {
                        self.compacted = true;
                        return Attempt::Retry;
                    }
                    Ok(false) => {}
                    Err(_) if cancel.is_cancelled() => return Attempt::Interrupted,
                    Err(e) => log::warn!("context overflow: compaction failed: {e}"),
                }
            }
        }
        Attempt::Failed(error)
    }
}

/// The request just recorded by the economy, scaled by the provider's last
/// measured density when available. Never use a previous step's input count.
fn rejected_prompt(agent: &Agent) -> u32 {
    let state = agent.economy.lock(agent.compaction_generation());
    state.last.as_ref().map_or(0, |last| {
        (f64::from(last.estimate) * state.density.unwrap_or(1.0)) as u32
    })
}

/// Read the limit, not the rejected input size or the requested output budget.
/// OpenAI, Google and Anthropic respectively.
fn stated_limit(message: &str) -> Option<u32> {
    let lower = message.to_ascii_lowercase();
    let value = [
        "maximum context length is ",
        "maximum number of tokens allowed (",
        "tokens > ",
    ]
    .into_iter()
    .find_map(|prefix| lower.split_once(prefix).map(|(_, rest)| rest))?;
    let digits = value
        .split(|c: char| !c.is_ascii_digit() && c != ',')
        .next()?;
    digits.replace(',', "").parse().ok().filter(|n| *n > 0)
}
