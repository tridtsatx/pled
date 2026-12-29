//! Context economy (spec `docs/superpowers/specs/2026-12-11-context-economy-design.md`
//! §1–§4): history cuts and compaction decided by their expected cost over the work
//! ahead instead of a fixed share of the window.
//!
//! - [`cost`]: the pure decision core (keep / cut / compact over N requests).
//! - [`horizon`], [`stats`]: N, cache odds and λ from the model's hints, the project's
//!   past sessions and fixed defaults.
//! - [`cuts`], [`milestones`]: candidate cuts with their R and T_eff; extra cache
//!   breakpoints for providers that cache at breakpoints only.
//! - [`state`], [`handles`], [`counter`], [`hints`]: per-agent marks and hints, result
//!   handles (`c17`) and the counter line, the `context` tool's host side.
//! - [`directed`]: the freehand profile's replacement of all of the above: the model's
//!   marks and compaction requests are carried out as they come, nothing is priced.
//! - [`evaluate`]: gathers the inputs at a moment (after a step, at a turn start, while
//!   waiting for subagents) and applies the decision through the existing stub and
//!   compaction machinery.
//!
//! Nothing here keeps a timer: every evaluation runs on an event.

use std::sync::Arc;

use pled_harness_types::{
    BillingUnit, CacheGranularity, Message, MidEditLoss, ModelRoute, PriceKind, Usage,
};

use pled_harness_provider::CompletionRequest;
use pled_harness_tools::registry::{MAX_TOOL_OUTPUT_BYTES, cap_output_bytes};

use crate::agent::Agent;
use crate::session::Session;

pub(crate) mod cost;
mod counter;
mod cuts;
mod directed;
pub(crate) mod evaluate;
mod handles;
mod hints;
pub(crate) mod horizon;
mod milestones;
mod state;
pub(crate) mod stats;

use cost::{Prices, Tariff};
pub(crate) use evaluate::{after_step, at_turn_start};
pub(crate) use hints::{hint, on_plan_change};
pub(crate) use state::AgentEconomy;
#[cfg(test)]
pub(crate) use state::Phase;

/// Dimensionless proxy weights for Devin subscription models without a public API price
/// (such as `devin/swe-2-1`): 10:1 uncached/cached input ratio and 5:1 output/input ratio,
/// used only inside the context-economy objective (never billed or shown as USD).
fn devin_proxy_pricing() -> pled_harness_types::Pricing {
    pled_harness_types::Pricing {
        input_per_m: 1.0,
        output_per_m: 5.0,
        cache_read_per_m: Some(0.1),
        cache_write_per_m: Some(1.0),
        ..Default::default()
    }
}

/// Use the same price precedence as billing. Only a verified plan allowance
/// can be evaluated without a price; an opaque plan needs its reference tariff.
fn tariff(session: &Session, route: &ModelRoute) -> Option<Tariff> {
    let reference = match session.route_pricing(route) {
        Some((PriceKind::Api, price)) => return Some(Tariff::Api(Prices(price))),
        Some((PriceKind::PlanReference, price)) => Some(Prices(price)),
        None => None,
    };
    let base = session
        .config
        .providers
        .get(&route.provider)
        .map(|p| p.base_url.as_str());
    let plan = pled_harness_provider::reference::plan::plan_of(&route.provider, base);
    match plan.map_or(BillingUnit::Unknown, |plan| plan.billing_unit()) {
        BillingUnit::PlanRequests => Some(Tariff::Requests),
        BillingUnit::PlanTokens => Some(Tariff::Tokens),
        BillingUnit::Unknown => reference.map(Tariff::Proxy).or_else(|| {
            (route.provider == "devin").then(|| Tariff::Proxy(Prices(devin_proxy_pricing())))
        }),
        BillingUnit::Money => None,
    }
}

/// The cache lifetime assumed where none is known: the shortest a provider documents.
pub(crate) const ASSUMED_TTL_SECS: u64 = 300;

/// The cache lifetime of `route`, the one value the economist and the idle planner both
/// read: the user's `context.idle.ttl`, else the cache profile's, which is what the
/// provider documents (`Session::cache_prior`) corrected by what this route's traffic
/// showed (a documented 5 minutes a gateway was seen to cut short is not trusted).
pub(crate) fn cache_ttl_secs(session: &Session, route: &ModelRoute) -> Option<u64> {
    session
        .config
        .context
        .idle
        .ttl_secs()
        .or_else(|| session.cache_profile(route).ttl_secs.map(u64::from))
        .filter(|ttl| *ttl > 0)
}

/// The hard ceiling of `route`: `min(compact_ceiling·W, θ_q)`, in tokens and as a
/// fraction of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ceiling {
    pub tokens: u32,
    pub fraction: f32,
}

pub(crate) fn ceiling(session: &Session, route: &ModelRoute) -> Ceiling {
    let window = crate::compaction::context_window(session, route);
    // The effective profile: an explicit `context.compaction_threshold` is already in it.
    let fraction = session.model_profile(route).compact_ceiling;
    let by_window = (window as f32 * fraction) as u32;
    let tokens = session
        .cache_profile(route)
        .quality_threshold_tokens
        .map_or(by_window, |q| q.min(by_window));
    Ceiling {
        tokens,
        fraction: if window > 0 {
            tokens as f32 / window as f32
        } else {
            fraction
        },
    }
}

/// Whether `agent`'s model gives hints (the `context` tool and result handles), as
/// pinned with its tool set (`Session::offered_tools`).
pub(crate) fn takes_hints(session: &Session, agent: &Agent) -> bool {
    session.profile_pin(agent).hints
}

/// Whether `agent` runs the freehand profile, as pinned with its tool set: the model
/// decides what leaves its context ([`directed`]) and the economy's cost formula, its
/// hard ceilings and its idle and delegation moments do not run. Only the overflow path
/// (`compaction::compact_overflow`, the provider refused the request) and `/compact`
/// still compact on the harness's own.
pub(crate) fn is_freehand(session: &Session, agent: &Agent) -> bool {
    session.profile_pin(agent).prompt.is_freehand()
}

/// Turn loop hook, as `req` goes out to `route`.
pub(crate) fn note_request(agent: &Agent, route: &ModelRoute, req: &CompletionRequest) {
    let estimate = req.estimate_input_tokens();
    let mut state = agent.economy.lock(agent.compaction_generation());
    if state.last.as_ref().is_some_and(|last| last.route != *route) {
        state.mixed_turn = state.mixed_turn || state.turn_requests != 0;
        state.turn_requests = 0;
        state.switch_to(route);
    }
    // The request itself carries the overhead from here on.
    state.prospect = None;
    state.requests = state.requests.saturating_add(1);
    state.turn_requests = state.turn_requests.saturating_add(1);
    state.last = Some(state::LastRequest {
        route: route.clone(),
        messages: req.messages.len(),
        overhead_estimate: overhead_estimate(req),
        estimate,
        reusable: (f64::from(estimate) * state.density.unwrap_or(1.0)) as u32,
    });
}

/// `chars/4` may be off by a third (dense code, Cyrillic) either way; a measured ratio
/// outside this band is a gateway's own accounting, not the tokenizer.
const DENSITY_BOUNDS: (f64, f64) = (0.25, 4.0);

/// The next request to `route` in provider tokens (including the step's reply and
/// results), its raw system/tool prefix and the density they were scaled by: the one
/// source of C for every economy decision ([`state::State::basis`]). The prefix stays
/// raw so a different history can be sized with the same single rounding. A route this
/// agent has not sent to is sized by the overhead the turn start estimated for it
/// ([`state::State::prospect`]) and the density known of it, never by another route's
/// last request; with nothing known the prefix is 0 and the density the default.
pub(crate) fn prompt_now(
    agent: &Agent,
    route: &ModelRoute,
    history_estimate: u32,
) -> (u32, u32, crate::compaction::Density) {
    let basis = agent
        .economy
        .lock(agent.compaction_generation())
        .basis(route);
    let density = crate::compaction::Density(basis.density);
    let overhead = basis.overhead.unwrap_or(0);
    (
        density.prompt(overhead, history_estimate, 0),
        overhead,
        density,
    )
}

/// What the next request would carry, in provider tokens, for a caller that has no plan
/// at hand (the idle compaction): the measured prompt's scale applied to the history now
/// plus the system prompt and tools. The request it re-sends names the overhead.
pub(crate) fn context_now(agent: &Agent, route: &ModelRoute, prefix: &CompletionRequest) -> u32 {
    let history = agent
        .history
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .estimated_tokens;
    let basis = agent
        .economy
        .lock(agent.compaction_generation())
        .basis(route);
    let overhead = basis.overhead.unwrap_or_else(|| overhead_estimate(prefix));
    crate::compaction::Density(basis.density).prompt(overhead, history, 0)
}

/// Estimated tokens `req` carries besides its history: system prompt and tools.
pub(crate) fn overhead_estimate(req: &CompletionRequest) -> u32 {
    let history = req
        .messages
        .iter()
        .fold(0u32, |sum, m| sum.saturating_add(m.estimate_tokens()));
    req.estimate_input_tokens().saturating_sub(history)
}

/// Turn loop hook, once the provider reported a request's usage.
pub(crate) fn note_usage(agent: &Agent, usage: &Usage) {
    if usage.input_tokens == 0 {
        return;
    }
    let prompt = u32::try_from(usage.input_tokens).unwrap_or(u32::MAX);
    let mut state = agent.economy.lock(agent.compaction_generation());
    if let Some(estimate) = state.last.as_ref().map(|last| last.estimate)
        && estimate > 0
    {
        let (low, high) = DENSITY_BOUNDS;
        let density = (f64::from(prompt) / f64::from(estimate)).clamp(low, high);
        state.density = Some(density);
        if let Some(last) = &mut state.last {
            last.reusable = prompt.min((f64::from(estimate) * density).round() as u32);
            let route = last.route.clone();
            state.remember_density(&route, density);
        }
    }
    if state.last_prompt > 0 && prompt > state.last_prompt {
        // EWMA, weight 1/4 on the new step.
        let step = prompt - state.last_prompt;
        state.growth = (state.growth.saturating_mul(3).saturating_add(step)) / 4;
    }
    state.last_prompt = prompt;
    state.last_output = u32::try_from(usage.output_tokens).unwrap_or(u32::MAX);
    state.last_reasoning = u32::try_from(usage.reasoning_tokens)
        .unwrap_or(u32::MAX)
        .min(state.last_output);
    let read = usage.cache_read_tokens.min(usage.input_tokens);
    state.last_hit_pct = Some((read * 100 / usage.input_tokens) as u8);
}

pub(crate) fn route_rates(session: &Session, route: &ModelRoute) -> Option<cost::RouteRates> {
    Some(cost::RouteRates {
        tariff: tariff(session, route)?,
        rewrite_tokens_per_s: session
            .cache_profile(route)
            .rewrite_tokens_per_s
            .map_or(cost::DEFAULT_REWRITE_TOKENS_PER_S, f64::from),
        output_tokens_per_s: output_tokens_per_s(session, route),
    })
}

pub(crate) fn weights(session: &Session) -> cost::Weights {
    let cfg = &session.config.context.economy;
    cost::Weights {
        time_per_s: cfg.time_weight,
        quota: cfg.quota_weight,
    }
}

/// `route`'s output speed: measured here, else the catalog's, else a low default.
pub(crate) fn output_tokens_per_s(session: &Session, route: &ModelRoute) -> f64 {
    session
        .providers
        .measured_speeds()
        .get(&route.provider, &route.model)
        .or_else(|| {
            session
                .providers
                .get(&route.provider)
                .and_then(|p| p.model_info(&route.model).tokens_per_sec)
        })
        .map(f64::from)
        .filter(|tps| *tps > 0.0)
        .unwrap_or(cost::DEFAULT_OUTPUT_TOKENS_PER_S)
}

/// What a history cut can lose of `route`'s reasoning: the cache profile's `mid_edit`,
/// but only on a wire that sends reasoning back for this model.
pub(crate) fn reasoning_loss(session: &Session, route: &ModelRoute) -> MidEditLoss {
    let resends = session
        .providers
        .get(&route.provider)
        .is_some_and(|p| p.resends_reasoning(&route.model));
    if resends {
        session.cache_profile(route).mid_edit
    } else {
        MidEditLoss::None
    }
}

/// Wire indices of `messages` (the request being built for `route`) that should carry
/// an extra cache breakpoint: subtask boundaries and a rolling one within the
/// provider's lookback (see [`milestones`]). Empty unless the route caches at
/// breakpoints only. Call before [`note_request`] for the same request.
pub(crate) fn cache_milestones(
    session: &Session,
    agent: &Agent,
    route: &ModelRoute,
    messages: &[Arc<Message>],
) -> Vec<usize> {
    let granularity = session.cache_profile(route).granularity;
    if !matches!(granularity, CacheGranularity::Breakpoints { .. }) {
        return Vec::new();
    }
    let (boundaries, prev_end, density) = {
        let state = agent.economy.lock(agent.compaction_generation());
        let seqs: Vec<u64> = state.milestones.iter().copied().collect();
        let prev = state
            .last
            .as_ref()
            .filter(|last| last.route == *route)
            .map(|last| last.messages);
        let density = state.basis(route).density;
        drop(state);
        let hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
        (
            evaluate::wire_indices(&hist, messages, &seqs),
            prev,
            density,
        )
    };
    let blocks: Vec<u32> = messages
        .iter()
        .map(|m| cuts::lookback_positions(m))
        .collect();
    let tokens: Vec<u32> = messages
        .iter()
        .map(|m| (f64::from(m.estimate_tokens()) * density) as u32)
        .collect();
    let request_ends: Vec<bool> = messages.iter().map(|m| cuts::ends_request(m)).collect();
    milestones::place_with_stride(
        &blocks,
        &tokens,
        &request_ends,
        &boundaries,
        prev_end,
        granularity,
    )
}

/// Cumulative history token offsets (estimate units, matching `context_breakdown`)
/// for the cache milestones placed on `agent`'s wire history for `route`.
pub(crate) fn milestone_tokens(session: &Session, agent: &Agent, route: &ModelRoute) -> Vec<u32> {
    let messages = {
        let hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
        hist.for_model()
    };
    let placed = cache_milestones(session, agent, route, &messages);
    if placed.is_empty() {
        return Vec::new();
    }
    let mut cum = 0u32;
    let mut next = 0usize;
    let mut out = Vec::with_capacity(placed.len());
    for (i, msg) in messages.iter().enumerate() {
        cum = cum.saturating_add(msg.estimate_tokens());
        if placed[next] == i {
            out.push(cum);
            next += 1;
            if next == placed.len() {
                break;
            }
        }
    }
    out
}

/// `CompletionRequest::history_cut_at` for a request to `route` carrying `messages`: the
/// wire index of the first message at or after the earliest cut since the last
/// compaction, when `route` rejects reasoning that no longer matches its prefix
/// ([`MidEditLoss::Rejected`], Anthropic thinking signatures) and the provider must drop
/// it. Providers that drop it silently, need it kept, or lose nothing get `None`.
pub(crate) fn mid_edit_point(
    session: &Session,
    agent: &Agent,
    route: &ModelRoute,
    messages: &[Arc<Message>],
) -> Option<usize> {
    match session.cache_profile(route).mid_edit {
        MidEditLoss::Rejected => {}
        MidEditLoss::None | MidEditLoss::SilentDrop | MidEditLoss::RequiresReasoning => {
            return None;
        }
    }
    let cut = agent
        .economy
        .lock(agent.compaction_generation())
        .first_cut?;
    let hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
    // The first wire message at or after the cut (the cut message itself may have been
    // rebuilt by the wire repair).
    let from = hist.message_seqs.partition_point(|seq| *seq < cut);
    hist.messages[from..]
        .iter()
        .find_map(|m| messages.iter().position(|w| Arc::ptr_eq(w, m)))
}

/// Append the handle tag (and, where the profile shows it, the counter line) to a tool
/// result's model-facing content. A profile with neither leaves it untouched.
pub(crate) fn tag_result(session: &Session, agent: &Agent, content: &mut String) {
    let route = agent.info().model;
    let profile = session.model_profile(&route);
    if !takes_hints(session, agent) && !profile.counter_line {
        return;
    }
    let handle = hints::next_handle(agent);
    let line = if profile.counter_line {
        counter_line(session, agent, &route, handle)
    } else {
        counter::tag(handle)
    };
    // The line rides inside the result's byte cap, never past it.
    let max = MAX_TOOL_OUTPUT_BYTES.saturating_sub(line.len() + 1);
    if content.len() > max {
        *content = cap_output_bytes(std::mem::take(content), max).into_owned();
    }
    content.push('\n');
    content.push_str(&line);
}

fn counter_line(session: &Session, agent: &Agent, route: &ModelRoute, handle: u32) -> String {
    let hit_pct = agent
        .economy
        .lock(agent.compaction_generation())
        .last_hit_pct;
    let cost_usd = session
        .usage
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .cost_usd;
    counter::line(&counter::Counter {
        handle,
        context: agent.context_tokens(),
        window: crate::compaction::context_window(session, route),
        hit_pct,
        cost_usd,
        pending: evaluate::pending_cut(session, agent, route),
    })
}

#[cfg(test)]
#[path = "economy_tests.rs"]
mod economy_tests;
