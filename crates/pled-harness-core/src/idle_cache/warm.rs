//! One keep-warm request and what it costs.

use futures::StreamExt;
use pled_harness_provider::prompt_cache::{WARM_MAX_OUTPUT_TOKENS, WARM_PING_TEXT};
use pled_harness_provider::{CompletionRequest, EventStream, ProviderError};
use pled_harness_types::cache_evidence::share;
use pled_harness_types::{StreamEvent, Usage};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{Plan, Seed, margin};
use crate::agent::Agent;
use crate::session::Session;
use crate::session_usage::SideRequest;

/// Reply text a warm request may stream before it is dropped: a transport that
/// ignores `max_output_tokens` (the ChatGPT backend) must not run a full answer.
const WARM_OUTPUT_CAP_CHARS: usize = 512;

/// Compare a single avoided rewrite with the whole series, in billed USD. A plan
/// counting tokens or requests saves neither by adding pings.
pub(super) fn pays(
    session: &Session,
    agent: &Agent,
    seed: &Seed,
    plan: &mut Plan,
    prefix: Usage,
    ping: Option<Usage>,
) -> bool {
    let Some(pricing) = session.billing_pricing(&seed.route) else {
        return false;
    };
    let Some(stats) = agent.economy.stats.get() else {
        return false;
    };
    let cache = session.cache_profile(&seed.route);
    if prefix.input_tokens < u64::from(cache.min_cacheable_tokens) {
        return false;
    }
    // Only returns after the current expiry and before the last extended expiry
    // benefit. Count every remaining deadline strictly inside warm_for.
    let period = plan.ttl - margin(plan.ttl);
    let remaining = plan.warm_for - plan.next.saturating_duration_since(plan.idle_since);
    let count = remaining.as_nanos().div_ceil(period.as_nanos());
    let expiry = (plan.next + margin(plan.ttl)).saturating_duration_since(plan.idle_since);
    let end = expiry.as_nanos() + count * period.as_nanos();
    let end_secs = u64::try_from(end / 1_000_000_000).unwrap_or(u64::MAX);
    let (Some(late), Some(too_late)) = (
        stats.p_think_longer(expiry.as_secs()),
        stats.p_think_longer(end_secs),
    ) else {
        return false;
    };
    let avoided = late - too_late;

    let mut fraction = cache.p_hit.clamp(0.0, 1.0);
    let mut input = prefix
        .input_tokens
        .saturating_add(prefix.output_tokens)
        .saturating_add(u64::from(pled_harness_types::estimate_tokens(
            WARM_PING_TEXT,
        )));
    if let Some(usage) = ping {
        plan.spent_usd += pricing.cost_usd(&usage);
        fraction = fraction.min(share(usage.cache_read_tokens, prefix.input_tokens));
        input = usage.input_tokens;
    }
    let read = (prefix.input_tokens as f64 * f64::from(fraction)).min(input as f64);
    let rates = pricing.prices_at(prefix.input_tokens);
    let saving = avoided * read * (rates.cache_write_per_m - rates.cache_read_per_m) / 1e6;
    let ping = pricing.prices_at(input);
    let cost = (read * ping.cache_read_per_m
        + (input as f64 - read) * ping.cache_write_per_m
        + f64::from(WARM_MAX_OUTPUT_TOKENS) * ping.output_per_m)
        / 1e6;
    saving > plan.spent_usd + count as f64 * cost
}

/// Only a finished ping with a confirmed prefix read can renew the deadline.
/// Account every accepted request, even if the stream ended early.
pub(super) async fn ping(
    session: &Session,
    agent: &Agent,
    seed: &Seed,
    token: &CancellationToken,
) -> Option<Usage> {
    let provider = session.resolve_model(&seed.route).await.ok()?;
    // A different provider cannot extend the cached prefix's lifetime.
    if provider.id() != seed.route.provider {
        return None;
    }
    let messages = agent
        .history
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .for_model();
    let history_cut_at = crate::economy::mid_edit_point(session, agent, &seed.route, &messages);
    // A breakpoint at the end of the history, not only on the ping: on a breakpoint
    // cache (Anthropic) the second ping would otherwise read the first ping's own entry
    // and let the history's entry expire, which the next real turn needs.
    let history_end = messages.len().checked_sub(1).into_iter().collect();
    let req = pled_harness_provider::prompt_cache::warm_request(CompletionRequest {
        cache_breakpoints: history_end,
        history_cut_at,
        messages,
        ..seed.request.clone()
    });
    let prompt_tokens = req.estimate_input_tokens();
    let sent_at = Instant::now();
    // Cancelled before the provider answered: nothing is known to be billed.
    let opened = tokio::select! {
        _ = token.cancelled() => return None,
        opened = provider.complete(req) => opened,
    };
    let mut stream = match opened {
        Ok(stream) => stream,
        Err(error) => {
            log::warn!("idle keep-warm failed: session={}: {error}", session.id);
            return None;
        }
    };
    let mut drained = Drained::default();
    let finished = tokio::select! {
        _ = token.cancelled() => None,
        result = drain(&mut stream, &mut drained) => Some(result),
    };
    // Cut, cancelled or failed mid-stream before the usage arrived: estimated from
    // the request, all of it priced as uncached input, so the cost is never low.
    let usage = drained.usage.unwrap_or_else(|| Usage {
        input_tokens: u64::from(prompt_tokens),
        output_tokens: u64::from(pled_harness_types::estimate_tokens_for_chars(
            drained.streamed,
        )),
        ..Usage::default()
    });
    if let Some(Err(error)) = &finished {
        log::warn!("idle keep-warm failed: session={}: {error}", session.id);
    }
    let confirmed = matches!(finished, Some(Ok(())))
        && drained.streamed <= WARM_OUTPUT_CAP_CHARS
        && !token.is_cancelled()
        && agent.compaction_generation() == seed.generation
        && agent
            .cache_obs
            .touch(&seed.route, seed.generation, sent_at, &usage);
    session
        .record_side_request(
            agent,
            &seed.route,
            usage,
            SideRequest::WarmPing,
            crate::measurements::Observation {
                estimated: drained.usage.is_none(),
                ..crate::measurements::Observation::reported(sent_at.elapsed())
            },
        )
        .await;
    confirmed.then_some(usage)
}

#[derive(Default)]
struct Drained {
    usage: Option<Usage>,
    streamed: usize,
}

/// Read the reply for its usage; tool calls are never assembled, text is dropped,
/// and the stream is let go past [`WARM_OUTPUT_CAP_CHARS`].
async fn drain(stream: &mut EventStream, drained: &mut Drained) -> Result<(), ProviderError> {
    while let Some(event) = stream.next().await {
        match event? {
            StreamEvent::Usage(reported) => {
                crate::session_usage::update_snapshot(
                    drained.usage.get_or_insert_default(),
                    reported,
                );
            }
            StreamEvent::TextDelta { text } | StreamEvent::ReasoningDelta { text } => {
                drained.streamed += text.len();
            }
            StreamEvent::ToolCallArgsDelta { delta, .. } => drained.streamed += delta.len(),
            StreamEvent::MessageStart { .. }
            | StreamEvent::ReasoningSignature { .. }
            | StreamEvent::ToolCallStart { .. }
            | StreamEvent::MessageEnd { .. } => {}
        }
        if drained.streamed > WARM_OUTPUT_CAP_CHARS {
            break;
        }
    }
    Ok(())
}
