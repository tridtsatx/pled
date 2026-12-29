//! The economy at a moment: gather what the decision needs (prices, cache odds, the
//! horizon, candidate cuts) and apply the verdict through the existing machinery —
//! `shake_calls` stubs for a cut, the compaction pipeline for a compaction. Between
//! applied decisions the history only grows.
//!
//! Moments: after every model step (the cache was just written; the hard ceilings are
//! enforced here), before the first request of every turn (cuts cost nothing extra when
//! its cache went cold), and while the main agent waits for subagents longer than its
//! cache lives (`idle_cache` calls [`while_delegating`] with the cached prompt).

use std::collections::HashSet;
use std::sync::Arc;

use pled_harness_provider::CompletionRequest;
use pled_harness_types::{CallId, Message, ModelRoute};

use super::cost::{self, CacheOdds, Decision, Inputs, Verdict};
use super::counter::PendingCut;
use super::cuts::{self, Batch};
use super::horizon::{self, Live};
use super::state::Phase;
use super::stats::{self, Stats};
#[path = "evaluate_helpers.rs"]
mod helpers;
use crate::agent::{Agent, History};
use crate::compaction::{self, Compacted};
use crate::session::Session;

/// Requests to wait before retrying an optional (`Verdict::Compact`) compaction whose
/// summary failed. Forced ceiling compactions ignore this cooldown.
const OPTIONAL_COMPACT_FAILURE_COOLDOWN_REQUESTS: u32 = 5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Moment {
    /// A model step settled; its request just wrote the cache.
    Step,
    /// Before a turn's first request; `cold` when the cache did not outlive the gap
    /// (or the route changed).
    TurnStart { cold: bool },
    /// The main agent waits for subagents; `p_cold` that its cache is cold when the
    /// first report arrives.
    Delegation { p_cold: f64 },
}

/// The decision and what applying it needs.
pub(crate) struct Plan {
    pub decision: Decision,
    /// What the decision read; `None` when only the ceiling was checked.
    pub inputs: Option<Inputs>,
    pub batch: Option<Batch>,
    summary: Option<compaction::Choice>,
    /// C.
    pub context: u32,
    /// The hard ceiling as a fraction of the window.
    pub threshold: f32,
}

/// Wire indices of the history messages with `seqs` (identity, not equality: the wire
/// list shares the history's `Arc`s).
pub(crate) fn wire_indices(hist: &History, wire: &[Arc<Message>], seqs: &[u64]) -> Vec<usize> {
    seqs.iter()
        .filter_map(|seq| {
            let i = hist.message_seqs.binary_search(seq).ok()?;
            let message = &hist.messages[i];
            wire.iter().position(|w| Arc::ptr_eq(w, message))
        })
        .collect()
}

/// The history as the next request would carry it.
struct Snapshot {
    wire: Vec<Arc<Message>>,
    rows: Vec<(u64, Arc<Message>)>,
    estimated: u32,
    milestones: Vec<usize>,
    previous: Option<String>,
}

fn snapshot(agent: &Agent, milestone_seqs: &[u64]) -> Snapshot {
    let hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
    let wire = hist.for_model();
    Snapshot {
        milestones: wire_indices(&hist, &wire, milestone_seqs),
        rows: hist.rows(),
        estimated: wire
            .iter()
            .fold(0u32, |sum, m| sum.saturating_add(m.estimate_tokens())),
        wire,
        previous: hist.summary.clone(),
    }
}

/// A manual or automatic cut shortens the prefix for both normal and summary
/// requests. Compute it once, while the history still has the same wire order.
pub(crate) fn record_cut(session: &Session, agent: &Agent, seq: u64) {
    let generation = agent.compaction_generation();
    let (route, sent, overhead, density, milestones) = {
        let mut state = agent.economy.lock(generation);
        state.record_cut(seq);
        let Some(last) = &state.last else { return };
        let density = state.density.unwrap_or(1.0);
        (
            last.route.clone(),
            (last.messages, last.reusable),
            (f64::from(last.overhead_estimate) * density) as u32,
            density,
            state.milestones.iter().copied().collect::<Vec<_>>(),
        )
    };
    let (wire, first, milestones) = {
        let hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
        let wire = hist.for_model();
        let first = hist
            .message_seqs
            .binary_search(&seq)
            .ok()
            .and_then(|i| wire.iter().position(|m| Arc::ptr_eq(m, &hist.messages[i])))
            .unwrap_or(0);
        if first >= sent.0 {
            return;
        }
        let milestones = wire_indices(&hist, &wire, &milestones);
        (wire, first, milestones)
    };
    let profile = session.cache_profile(&route);
    let sizes = cuts::WireSizes::of(&wire, density);
    let placed = super::milestones::place_with_stride(
        sizes.blocks(),
        sizes.tokens(),
        sizes.request_ends(),
        &milestones,
        (sent.0 > 0).then_some(sent.0),
        profile.granularity,
    );
    let layout = sizes.layout(sent.1, overhead, &placed, profile.cut_reuse(), sent);
    let reusable = layout.reusable(first, profile.granularity);
    // The next response is compared with what the cache kept before the cut: in the
    // provider's tokens like everything else here, not the last prompt less a `chars/4`
    // history (whose error and growth since that request would land in the overhead).
    agent.cache_obs.note_cut(u64::from(layout.kept(first)));
    if let Some(last) = &mut agent.economy.lock(generation).last {
        last.reusable = reusable;
    }
}

/// The project's stats if the main agent already loaded them (sync callers).
fn loaded_stats(session: &Session) -> Arc<Stats> {
    session
        .main_agent()
        .and_then(|main| main.economy.stats.get().cloned())
        .unwrap_or_default()
}

/// Everything decided at `moment`: `None` when there is nothing to do.
fn plan(
    session: &Session,
    agent: &Agent,
    route: &ModelRoute,
    moment: Moment,
    stats: &Stats,
    model_marks_only: bool,
) -> Option<Plan> {
    // A loop transport keeps its own context; its turn checks the ceiling itself.
    if session
        .providers
        .get(&route.provider)
        .is_some_and(|p| p.loop_transport().is_some())
    {
        return None;
    }
    let cfg = &session.config.context.economy;
    let profile = session.model_profile(route);
    let cache = session.cache_profile(route);
    let ceiling = super::ceiling(session, route);
    let window = crate::compaction::context_window(session, route);
    let generation = agent.compaction_generation();
    let (
        phase,
        remaining,
        requests,
        turn_requests,
        compact_cooldown_until,
        basis,
        marks,
        milestone_seqs,
        sent,
    ) = {
        let s = agent.economy.lock(generation);
        (
            s.phase,
            s.remaining_hint(),
            s.requests,
            s.turn_requests,
            s.compact_cooldown_until,
            s.basis(route),
            s.marks.iter().cloned().collect::<Vec<_>>(),
            s.milestones.iter().copied().collect::<Vec<_>>(),
            s.last
                .as_ref()
                .filter(|last| last.route == *route)
                .map_or((0, 0), |last| (last.messages, last.reusable)),
        )
    };
    let snap = snapshot(agent, &milestone_seqs);
    // In provider tokens, as of now (the step's reply and results included).
    let (context, raw_overhead, density) = super::prompt_now(agent, route, snap.estimated);
    let overhead = density.scale(raw_overhead);
    let (growth, last_output) = (basis.growth, basis.last_output);
    // The next reply needs its room in the window too, at least as much as the last one.
    let reply_reserve = last_output.max(crate::compaction::REPLY_RESERVE_TOKENS);
    let hard_cap = ceiling.tokens.min(window.saturating_sub(reply_reserve));
    // The ceiling as a fraction of the window: the gate of a forced compaction and the
    // size a folded prompt must fit under (`compaction::preview`).
    let threshold = ceiling.fraction.min(hard_cap as f32 / window as f32);
    let forced_only = |context: u32| {
        (context >= hard_cap).then_some(Plan {
            inputs: None,
            decision: Decision {
                verdict: Verdict::Forced(cost::Ceiling::Window),
                keep: 0.0,
                cut: None,
                compact: None,
            },
            batch: None,
            summary: None,
            context,
            threshold,
        })
    };
    if !cfg.enabled {
        return forced_only(context);
    }
    let Some(tariff) = super::tariff(session, route) else {
        return forced_only(context);
    };

    let ttl = super::cache_ttl_secs(session, route);
    let p_hit = f64::from(cache.p_hit).clamp(0.0, 1.0);
    let main = agent.id().is_main();
    let model_key = route.to_string();
    let per_turn = stats
        .requests_per_turn(&model_key)
        .unwrap_or(horizon::DEFAULT_REQUESTS_PER_TURN);
    let later = if main {
        let p_think = ttl
            .and_then(|ttl| stats.p_think_longer(ttl))
            .unwrap_or(horizon::DEFAULT_P_THINK_LONGER);
        horizon::later_warm(p_hit, p_think, per_turn)
    } else {
        p_hit
    };
    let (now, first) = match moment {
        Moment::Step | Moment::TurnStart { cold: false } => (p_hit, p_hit),
        Moment::TurnStart { cold: true } => (0.0, 0.0),
        Moment::Delegation { p_cold } => (p_hit, p_hit * (1.0 - p_cold)),
    };
    let typical = if main {
        stats.requests_per_turn(&model_key)
    } else {
        stats.subagent_requests(&model_key)
    };
    // Waiting for a report: the turn it starts is the work ahead.
    let done = match moment {
        Moment::Delegation { .. } => typical.unwrap_or(per_turn),
        Moment::Step | Moment::TurnStart { .. } => turn_requests,
    };
    let (recent_steps, recent_prose) = helpers::recent_loop_shape(&snap.rows);
    let (mut n, source) = horizon::horizon(remaining, typical, done, main);
    if source != horizon::Source::Hint {
        n = horizon::tool_loop_horizon(n, recent_steps, recent_prose);
    }
    let pressure = if source == horizon::Source::Hint {
        0.0
    } else {
        horizon::context_pressure(context, window)
    };
    let mut compacted = context;
    let mut summary = None;
    let optional_compact_cooled = context < hard_cap && requests < compact_cooldown_until;
    if !optional_compact_cooled
        && (snap.rows.len() > session.config.context.keep_recent_messages || context >= hard_cap)
    {
        let preview = compaction::preview(
            session,
            route,
            &snap.rows,
            snap.previous.as_deref(),
            raw_overhead,
            density,
            threshold,
        );
        if preview.folded > 0 {
            let cached = !matches!(moment, Moment::TurnStart { cold: true });
            let choice = compaction::select(
                session,
                agent,
                &preview,
                snap.previous.is_some(),
                route,
                cached,
                context,
            );
            if choice.quote.is_some() {
                let pins = compaction::collect_pinned(session, &agent.id());
                compacted = preview.compacted_prompt(raw_overhead, &pins);
                summary = Some(choice);
            }
        }
    }
    let sizes = cuts::WireSizes::of(&snap.wire, density.0);
    let placed = super::milestones::place_with_stride(
        sizes.blocks(),
        sizes.tokens(),
        sizes.request_ends(),
        &snap.milestones,
        (sent.0 > 0).then_some(sent.0),
        cache.granularity,
    );
    let layout = sizes.layout(context, overhead, &placed, cache.cut_reuse(), sent);
    let inputs = Inputs {
        tariff,
        weights: super::weights(session),
        rewrite_tokens_per_s: cache
            .rewrite_tokens_per_s
            .map_or(cost::DEFAULT_REWRITE_TOKENS_PER_S, f64::from),
        cache: CacheOdds { now, first, later },
        context,
        reusable: layout.shared,
        overhead,
        window,
        ceiling: profile.compact_ceiling,
        reply_reserve,
        quality: cache.quality_threshold_tokens,
        horizon: n,
        growth,
        output_per_request: last_output,
        lambda: horizon::lambda(phase),
        compacted,
        summary: summary.as_ref().and_then(|choice| choice.quote),
    };

    let targets = if model_marks_only {
        marks.into_iter().collect()
    } else {
        cuts::targets(profile.pruning, &snap.rows, &marks)
    };
    // Every size in the provider's tokens, like `context` and `overhead`.
    let mut items: Vec<cuts::CutItem> = cuts::candidates(&snap.wire, &targets)
        .into_iter()
        .map(|candidate| cuts::CutItem {
            index: candidate.index,
            removed: density.scale(candidate.removed),
            target: cuts::CutTarget::Tool(candidate.call),
        })
        .collect();
    if !model_marks_only {
        for mut injected in cuts::injected_candidates(&snap.wire, &snap.rows) {
            injected.removed = density.scale(injected.removed);
            items.push(injected);
        }
    }
    items.sort_by_key(|item| item.index);
    let best = cuts::batches_all(
        &snap.wire,
        &layout,
        &items,
        cache.granularity,
        super::reasoning_loss(session, route),
        sizes.density(),
    )
    .into_iter()
    .map(|suffix| {
        let raw = cost::cut_cost(&inputs, &suffix.cut);
        let bonus = cost::cut_pressure_bonus(&inputs, suffix.cut.removed, pressure);
        (suffix, (raw - bonus).max(0.0))
    })
    .min_by(|a, b| a.1.total_cmp(&b.1));
    let decision = cost::decide(&inputs, best.map(|(_, cost)| cost));
    let batch = best.map(|(suffix, _)| suffix.batch_all(&items));
    if log::log_enabled!(log::Level::Debug) {
        log::debug!(
            "economy: session={} agent={} route={route} moment={moment:?} C={context} \
             W={window} overhead={overhead} N={n} ({source:?}) \
             cache now/first/later={now:.2}/{first:.2}/{later:.2} λ={:.2} growth={growth} \
             cut={:?} compact pays after {:?} → {decision} (unit: {})",
            session.id,
            agent.id(),
            inputs.lambda,
            batch.as_ref().map(|b| (b.first, b.calls.len(), b.cut)),
            cost::compact_break_even(&inputs),
            cost::unit_label(inputs.tariff.billing()),
        );
    }
    Some(Plan {
        decision,
        inputs: Some(inputs),
        batch,
        summary,
        context,
        threshold,
    })
}

/// The cut the model's pending marks would make next, for the counter line and the
/// `context` tool's reply. Sync: reads the stats only if already loaded.
pub(crate) fn pending_cut(
    session: &Session,
    agent: &Agent,
    route: &ModelRoute,
) -> Option<PendingCut> {
    // The freehand profile cuts what is marked as soon as the step ends: nothing pends.
    if super::is_freehand(session, agent) {
        return None;
    }
    if agent
        .economy
        .lock(agent.compaction_generation())
        .marks
        .is_empty()
    {
        return None;
    }
    let stats = loaded_stats(session);
    let plan = plan(session, agent, route, Moment::Step, &stats, true)?;
    let (inputs, batch) = (plan.inputs?, plan.batch?);
    let handle = {
        let hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
        let wire = hist.for_model();
        let message = wire.get(batch.first)?;
        super::handles::tagged(std::slice::from_ref(message))
            .map(|(h, _)| h)
            .min()?
    };
    Some(PendingCut {
        handle,
        rewrite: batch.cut.rewrite,
        pays_after: cost::cut_break_even(&inputs, &batch.cut),
    })
}

/// After every model step (the history is closed: every `tool_use` answered). Replaces
/// the fixed `compaction_threshold` check; the hard ceilings are enforced here too.
pub(crate) async fn after_step(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    route: &ModelRoute,
    cancel: &tokio_util::sync::CancellationToken,
) {
    if cancel.is_cancelled() {
        return;
    }
    if super::is_freehand(session, agent) {
        return super::directed::after_step(session, agent, cancel).await;
    }
    let stats = stats::load(session).await;
    if cancel.is_cancelled() {
        return;
    }
    let plan = plan(session, agent, route, Moment::Step, &stats, false);
    // A boundary is a moment: the next steps are mid-work again.
    {
        let mut state = agent.economy.lock(agent.compaction_generation());
        if state.phase == Phase::Boundary {
            state.phase = Phase::MidWork;
        }
    }
    let Some(plan) = plan else {
        return;
    };
    let cached = match plan.decision.verdict {
        Verdict::Compact | Verdict::Forced(_) => {
            if cancel.is_cancelled() {
                return;
            }
            crate::compaction::cached_prefix(session, agent, route).await
        }
        Verdict::Keep | Verdict::Cut => None,
    };
    if cancel.is_cancelled() {
        return;
    }
    execute(
        session,
        agent,
        route,
        plan,
        cached
            .as_ref()
            .map(crate::compaction::CachedPrefix::as_cached),
        cancel,
    )
    .await;
}

/// Whether the cache of a route did not outlive `gap`, the time since its last request
/// (`None`: no request of this generation went there). A lifetime nobody knows is taken
/// to be [`super::ASSUMED_TTL_SECS`], the shortest in use: the gap of a night is never warm.
fn cache_is_cold(gap: Option<u64>, ttl: Option<u64>) -> bool {
    gap.is_none_or(|gap| gap > ttl.unwrap_or(super::ASSUMED_TTL_SECS))
}

/// Before the first request of a turn. When the cache did not survive the gap (or the
/// route changed) the next request rewrites everything anyway: pending cuts are free
/// and a compaction reads at the input price. A warm start decides cuts too: the new
/// turn moves the horizon and the rules' kept turns (results of an older user turn
/// become cuttable), and cutting before the turn's first request rewrites the least.
pub(crate) async fn at_turn_start(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    route: &ModelRoute,
    cancel: &tokio_util::sync::CancellationToken,
) {
    if cancel.is_cancelled() {
        return;
    }
    let ttl = super::cache_ttl_secs(session, route);
    let cold = {
        let mut state = agent.economy.lock(agent.compaction_generation());
        state.turn_requests = 0;
        state.mixed_turn = false;
        if state.last.as_ref().is_some_and(|last| last.route != *route) {
            state.remaining = None;
        }
        let gap = agent
            .cache_obs
            .gap_secs(route, agent.compaction_generation());
        cache_is_cold(gap, ttl)
    };
    // The freehand profile cuts and compacts after a step, never at a turn's start.
    if super::is_freehand(session, agent) {
        return;
    }
    // No request of this agent went to `route` (a resumed session, a model switch):
    // nothing measured says what the system prompt and tools weigh there, so size what
    // the turn is about to send, with the same estimate a request gets.
    let unmeasured = !agent
        .economy
        .lock(agent.compaction_generation())
        .last
        .as_ref()
        .is_some_and(|last| last.route == *route);
    if unmeasured {
        if cancel.is_cancelled() {
            return;
        }
        let overhead = crate::turn::system::request_overhead(session, agent, route).await;
        agent.economy.lock(agent.compaction_generation()).prospect =
            overhead.map(|tokens| (route.clone(), tokens));
    }
    if cancel.is_cancelled() {
        return;
    }
    let stats = stats::load(session).await;
    if cancel.is_cancelled() {
        return;
    }
    let Some(plan) = plan(
        session,
        agent,
        route,
        Moment::TurnStart { cold },
        &stats,
        false,
    ) else {
        return;
    };
    // Warm: a cut, and the hard ceiling the new input crossed (the turn's first request
    // must not go out over it), are applied here, the summary read from the warm
    // prefix. A compaction that is only cheaper waits for the step after the request.
    let cached = match plan.decision.verdict {
        Verdict::Compact if !cold => {
            crate::measurements::Decision::new(agent, route, &plan)
                .record(session, agent)
                .await;
            return;
        }
        Verdict::Forced(_) if !cold => {
            if cancel.is_cancelled() {
                return;
            }
            crate::compaction::cached_prefix(session, agent, route).await
        }
        Verdict::Keep | Verdict::Cut | Verdict::Compact | Verdict::Forced(_) => None,
    };
    if cancel.is_cancelled() {
        return;
    }
    execute(
        session,
        agent,
        route,
        plan,
        cached
            .as_ref()
            .map(crate::compaction::CachedPrefix::as_cached),
        cancel,
    )
    .await;
}

/// The main agent ended its turn with live subagents and holds its turn lock (see
/// `idle_cache`). If the first report will likely find the cache cold, decide now,
/// on the hot cache: pending cuts cost nothing (the return rewrites anyway) and a
/// summary reads the cached `prefix` at the cache price. Returns the compaction, for
/// its usage.
pub(crate) async fn while_delegating(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    route: &ModelRoute,
    prefix: &CompletionRequest,
    cancel: &tokio_util::sync::CancellationToken,
) -> Option<Compacted> {
    if cancel.is_cancelled() || super::is_freehand(session, agent) {
        return None;
    }
    let ttl = super::cache_ttl_secs(session, route)?;
    let stats = stats::load(session).await;
    if cancel.is_cancelled() {
        return None;
    }
    let now_ms = pled_harness_types::now_ms();
    let live: Vec<_> = session
        .agents
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .values()
        .filter(|a| !a.id().is_main() && a.status().is_live())
        .map(|a| a.info())
        .collect();
    if live.is_empty() {
        return None;
    }
    let keys: Vec<String> = live
        .iter()
        .map(|info| format!("{}/{}", info.model.provider, info.model.model))
        .collect();
    let waits: Vec<Live<'_>> = live
        .iter()
        .zip(&keys)
        .map(|(info, key)| Live {
            elapsed: now_ms.saturating_sub(info.started_at_ms) / 1_000,
            past: stats.subagent_secs(key),
            fallback: horizon::fallback_run_secs(session.providers.model_tier(&info.model)),
        })
        .collect();
    let p_cold = horizon::p_wait_longer(&waits, ttl);
    log::debug!(
        "economy: session={} waiting for {} subagent(s), P(cache cold on return)={p_cold:.2}",
        session.id,
        live.len()
    );
    if p_cold <= 0.0 {
        return None;
    }
    let plan = plan(
        session,
        agent,
        route,
        Moment::Delegation { p_cold },
        &stats,
        false,
    )?;
    let cached = crate::compaction::Cached { prefix, route };
    if cancel.is_cancelled() {
        return None;
    }
    execute(session, agent, route, plan, Some(cached), cancel).await
}

/// Apply `plan`. A cost-based compaction runs the summary whatever the size; a hard
/// ceiling runs the gated pipeline (shake first).
async fn execute(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    route: &ModelRoute,
    plan: Plan,
    cached: Option<crate::compaction::Cached<'_>>,
    cancel: &tokio_util::sync::CancellationToken,
) -> Option<Compacted> {
    let mut reading = crate::measurements::Decision::new(agent, route, &plan);
    let result = match plan.decision.verdict {
        Verdict::Keep => {
            reading.record(session, agent).await;
            return None;
        }
        Verdict::Cut => {
            if let Some(batch) = &plan.batch {
                let stubbed = apply_cut(session, agent, route, batch).await;
                if stubbed.results != 0 {
                    reading.executed = "cut";
                }
                reading.results = stubbed.results;
                reading.freed = stubbed.freed;
                reading.rewrite = Some(batch.cut.rewrite);
            }
            reading.record(session, agent).await;
            return None;
        }
        Verdict::Compact => {
            compaction::compact_priced(
                session,
                agent,
                plan.context,
                cached,
                plan.threshold,
                plan.summary.as_ref()?,
                Some(cancel),
            )
            .await
        }
        Verdict::Forced(_) => {
            compaction::compact_decided(
                session,
                agent,
                plan.context,
                cached,
                false,
                plan.threshold,
                Some(cancel),
            )
            .await
        }
    };
    if matches!(
        &result,
        Err(crate::CoreError::Provider(
            pled_harness_provider::ProviderError::Cancelled
        ))
    ) {
        reading.executed = "cancelled";
        reading.record(session, agent).await;
        log::debug!(
            "compaction cancelled: session={} agent={}",
            session.id,
            agent.id()
        );
        return None;
    }
    if matches!(plan.decision.verdict, Verdict::Compact)
        && (matches!(&result, Ok(compacted) if !compacted.changed && compacted.summary_requests > 0)
            || result.is_err())
    {
        let mut state = agent.economy.lock(agent.compaction_generation());
        state.compact_cooldown_until = state
            .requests
            .saturating_add(OPTIONAL_COMPACT_FAILURE_COOLDOWN_REQUESTS);
    }
    if matches!(plan.decision.verdict, Verdict::Forced(_))
        && matches!(&result, Ok(compacted) if !compacted.changed)
    {
        note_stuck(session, agent, plan.context);
    }
    reading.executed = match &result {
        Ok(compacted) if compacted.changed => "compact",
        Ok(_) => "keep",
        Err(_) => "failed",
    };
    reading.record(session, agent).await;
    match result {
        Ok(compacted) => Some(compacted),
        Err(error) => {
            log::warn!(
                "compaction failed: session={} agent={}: {error}",
                session.id,
                agent.id()
            );
            None
        }
    }
}

/// A hard ceiling asked for a compaction and it changed nothing: nothing is left to fold
/// (a single message, the pinned tail) or to shake. No summary was paid for; the next
/// request goes out over the ceiling and meets the provider's own limit, which the
/// overflow recovery handles. Said once per generation instead of on every step.
fn note_stuck(session: &Session, agent: &Agent, context: u32) {
    let first = !std::mem::replace(
        &mut agent
            .economy
            .lock(agent.compaction_generation())
            .ceiling_stuck,
        true,
    );
    if first {
        session.emit_notice(
            agent,
            pled_harness_types::ToastLevel::Warn,
            format!(
                "Context is ~{} tokens, over its compaction ceiling, and nothing more can be folded or shaken",
                pled_harness_types::time::format_tokens(u64::from(context))
            ),
        );
    }
}

async fn apply_cut(
    session: &Session,
    agent: &Agent,
    route: &ModelRoute,
    batch: &Batch,
) -> crate::context_breakdown::Stubbed {
    let mut stubbed = crate::context_breakdown::Stubbed {
        results: 0,
        freed: 0,
        first_seq: None,
    };
    if !batch.calls.is_empty() {
        let targets: HashSet<CallId> = batch.calls.iter().cloned().collect();
        // Records the cut for the provider and the cache evidence too.
        let tools = crate::context_breakdown::stub_results(session, agent, &targets).await;
        agent
            .economy
            .lock(agent.compaction_generation())
            .marks
            .retain(|call| !targets.contains(call));
        stubbed = tools;
    }
    if !batch.injected.is_empty() {
        let injected = helpers::stub_injected_messages(session, agent, &batch.injected).await;
        stubbed.results = stubbed.results.saturating_add(injected.results);
        stubbed.freed = stubbed.freed.saturating_add(injected.freed);
        stubbed.first_seq = match (stubbed.first_seq, injected.first_seq) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
    helpers::log_cut(session, agent, route, &stubbed, batch.cut.rewrite);
    stubbed
}

#[cfg(test)]
#[path = "evaluate_tests.rs"]
mod evaluate_tests;
#[cfg(test)]
#[path = "turn_start_tests.rs"]
mod turn_start_tests;
