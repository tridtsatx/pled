//! Idle prompt-cache keep-warm and pre-expiry compaction (`[context.idle]`, spec §8).
//!
//! Providers keep a prompt prefix cached for a TTL after its last write or reuse
//! (resolved as the economy does, `economy::cache_ttl_secs`: the `ttl` override, else
//! the cache profile's lifetime: what the provider documents, corrected by what the
//! route's traffic showed); after a longer break the next turn re-sends the
//! whole context uncached. When the main agent goes idle this arms ONE one-shot
//! deadline at `last request + ttl − margin`. On fire, if the agent is still idle:
//!
//! - `warm`: re-send the cached prefix (the last request's system prompt and tools,
//!   the current history) plus one fixed ping message, `max_output_tokens = 16`.
//!   Nothing is added to history, tool calls in the reply are never assembled, the
//!   reply is dropped. Its tokens and cost go into the session totals as a warm
//!   ping, not a turn. Only while the expected saving covers the series, with
//!   confirmed reads and `warm_for` as a hard limit.
//! - `compact`: the existing compaction pipeline, once, if the context is at least
//!   `compact_min_tokens` (0 = half the window), with the turn lock held. When the
//!   summary runs on the cached route its request is the cached prompt itself plus
//!   one instruction (`compaction::hot`), so the history is a cache read. The
//!   summary calls' tokens and cost go into the session totals, not as a turn.
//! - `warm-then-compact`: warm until `warm_for`, then compact at the next deadline.
//!
//! Timers: `off` (the default), a model with no known TTL, or a subagent arm
//! nothing. Otherwise exactly one sleeping task per main agent, cancelled by the
//! next turn start (`disarm` in `start_claimed_turn`), by dropping the agent, or by
//! finishing; while it sleeps it holds only weak references. Esc stops an in-flight
//! idle compaction or delegation decision before commit.
//!
//! Delegation wait (`[context.economy] delegation`, spec §4): when the turn ends with
//! live subagents the same task first lets the economy decide at once, under the turn
//! lock, on the still-hot cache (`economy::evaluate::while_delegating`): cuts and a
//! summary of the cached prompt now instead of a full rewrite when the report comes
//! back to a cold cache. No deadline: it runs right after the turn's lock is released,
//! and a turn that starts first cancels it. Skipped under keep-warm pings.
//!
//! Main agent only: a subagent's history is dropped when it finishes, so it has no
//! cache worth keeping, and warming N idle agents multiplies the cost for contexts
//! nobody is about to reuse.

mod warm;

use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use pled_harness_provider::CompletionRequest;
use pled_harness_types::{IdleCacheMode, ModelRoute};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::agent::Agent;
use crate::session::Session;

#[cfg(test)]
#[path = "idle_cache_tests.rs"]
mod idle_cache_tests;

/// The main agent's last real request, without its messages (the warm request
/// reads the current history instead). One per agent, replaced on every request.
struct Seed {
    request: CompletionRequest,
    /// Where it went (the implementer under fusion).
    route: ModelRoute,
    /// The agent's own model then: a model switch while idle makes the cache moot.
    agent_model: ModelRoute,
    /// The route's cache lifetime as the economy resolves it (`economy::cache_ttl_secs`:
    /// the `ttl` override, else the corrected profile's), read at the request so
    /// arming needs no lookup. One source for both.
    ttl: Option<Duration>,
    sent_at: Instant,
    generation: u64,
}

#[derive(Default)]
struct State {
    seed: Option<Arc<Seed>>,
    armed: Option<CancellationToken>,
}

/// Per-agent slot: the seed and the token of the one armed deadline.
#[derive(Default)]
pub(crate) struct IdleCache {
    state: Mutex<State>,
}

impl IdleCache {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Cancel the armed deadline (and an in-flight warm request), if any.
    pub(crate) fn disarm(&self) {
        if let Some(token) = self.lock().armed.take() {
            token.cancel();
        }
    }

    #[cfg(test)]
    pub(crate) fn is_armed(&self) -> bool {
        self.lock()
            .armed
            .as_ref()
            .is_some_and(|token| !token.is_cancelled())
    }
}

impl Drop for IdleCache {
    fn drop(&mut self) {
        self.disarm();
    }
}

/// Turn loop hook, right before a request goes out: remember what the cache holds.
/// Free when the mode is off or the agent is a subagent.
pub(crate) fn note_request(
    session: &Session,
    agent: &Agent,
    route: &ModelRoute,
    req: &CompletionRequest,
) {
    // The freehand profile has no idle moment: no seed means no timer, no keep-warm ping
    // and no idle compaction can be built from it.
    if (session.config.context.idle.mode == IdleCacheMode::Off && !delegation_on(session))
        || !agent.id().is_main()
        || crate::economy::is_freehand(session, agent)
    {
        return;
    }
    let seed = Seed {
        request: CompletionRequest {
            cache_breakpoints: Vec::new(),
            history_cut_at: None,
            model: req.model.clone(),
            system_static: req.system_static.clone(),
            system_dynamic: req.system_dynamic.clone(),
            messages: Vec::new(),
            tools: req.tools.clone(),
            effort: req.effort,
            max_output_tokens: req.max_output_tokens,
            cache_key: req.cache_key.clone(),
            wait_observer: Default::default(),
        },
        route: route.clone(),
        agent_model: agent
            .info
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .model
            .clone(),
        ttl: crate::economy::cache_ttl_secs(session, route).map(Duration::from_secs),
        sent_at: Instant::now(),
        generation: agent.compaction_generation(),
    };
    agent.idle.lock().seed = Some(Arc::new(seed));
}

/// One idle period; its spending resets only after a real turn.
#[derive(Clone, Copy, Debug)]
struct Plan {
    mode: IdleCacheMode,
    ttl: Duration,
    warm_for: Duration,
    idle_since: Instant,
    next: Instant,
    spent_usd: f64,
}

/// Lifecycle hook: a main-agent turn ended and still holds the turn lock, so no
/// other turn can start (and disarm) before this has armed. Synchronous: nothing is
/// awaited under that lock.
pub(crate) fn arm(session: &Arc<Session>, agent: &Arc<Agent>) {
    let cfg = &session.config.context.idle;
    // A seed from before a profile switch must not arm timers either.
    if !agent.id().is_main() || crate::economy::is_freehand(session, agent) {
        return;
    }
    // Waiting for subagents (`economy`): decided at once, unless keep-warm pings hold
    // the cache through the wait anyway.
    let delegating = delegation_on(session)
        && !matches!(
            cfg.mode,
            IdleCacheMode::Warm | IdleCacheMode::WarmThenCompact
        )
        && session.live_subagents() > 0;
    let Some(seed) = agent.idle.lock().seed.clone() else {
        return;
    };
    let ttl = seed
        .ttl
        // Unknown lifetime: the idle modes stay inert.
        .filter(|ttl| !ttl.is_zero() && cfg.mode != IdleCacheMode::Off);
    let plan = ttl.and_then(|ttl| {
        let mut plan = Plan {
            mode: cfg.mode,
            ttl,
            warm_for: Duration::from_secs(cfg.warm_for_secs()),
            idle_since: Instant::now(),
            next: deadline(seed.sent_at, ttl),
            spent_usd: 0.0,
        };
        plan.schedule(session, agent, &seed, None).then_some(plan)
    });
    if plan.is_none() && !delegating {
        return;
    }
    let token = CancellationToken::new();
    if let Some(previous) = agent.idle.lock().armed.replace(token.clone()) {
        previous.cancel();
    }
    tokio::spawn(run(
        Arc::downgrade(session),
        Arc::downgrade(agent),
        seed,
        Armed { plan, delegating },
        token,
    ));
}

/// `[context.economy] delegation` (and the economy itself) is on.
fn delegation_on(session: &Session) -> bool {
    let economy = &session.config.context.economy;
    economy.enabled && economy.delegation
}

/// What one armed task does: the delegation decision first (at once), then the idle
/// plan's deadlines.
struct Armed {
    plan: Option<Plan>,
    delegating: bool,
}

/// How long before the expiry the deadline fires: room for the request to reach
/// the provider (queueing, retries) while the prefix is still cached.
fn margin(ttl: Duration) -> Duration {
    (ttl / 10)
        .clamp(Duration::from_secs(15), Duration::from_secs(60))
        .min(ttl / 2)
}

fn deadline(last_request: Instant, ttl: Duration) -> Instant {
    last_request + (ttl - margin(ttl))
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Warm,
    Compact,
    Stop,
}

/// What a fired deadline does, `idle_for` after the turn ended.
fn step(mode: IdleCacheMode, idle_for: Duration, warm_for: Duration) -> Step {
    let warming = idle_for < warm_for;
    match mode {
        IdleCacheMode::Off => Step::Stop,
        IdleCacheMode::Warm if warming => Step::Warm,
        IdleCacheMode::Warm => Step::Stop,
        IdleCacheMode::Compact => Step::Compact,
        IdleCacheMode::WarmThenCompact if warming => Step::Warm,
        IdleCacheMode::WarmThenCompact => Step::Compact,
    }
}

impl Plan {
    fn schedule(
        &mut self,
        session: &Session,
        agent: &Agent,
        seed: &Seed,
        ping: Option<pled_harness_types::Usage>,
    ) -> bool {
        if self.mode == IdleCacheMode::Compact {
            return true;
        }
        let Some((at, prefix)) = agent.cache_obs.warm_prefix(&seed.route, seed.generation) else {
            return false;
        };
        if at < seed.sent_at || at.elapsed() >= self.ttl {
            return false;
        }
        self.next = deadline(at, self.ttl);
        let idle = self.next.saturating_duration_since(self.idle_since);
        match step(self.mode, idle, self.warm_for) {
            Step::Stop => false,
            Step::Compact => true,
            Step::Warm => {
                if warm::pays(session, agent, seed, self, prefix, ping) {
                    return true;
                }
                // Do not move an opted-in compaction earlier just because pings don't pay.
                if self.mode == IdleCacheMode::WarmThenCompact
                    && let Some(at) = self.idle_since.checked_add(self.warm_for)
                {
                    self.next = at;
                    return true;
                }
                false
            }
        }
    }
}

async fn run(
    session: Weak<Session>,
    agent: Weak<Agent>,
    seed: Arc<Seed>,
    armed: Armed,
    token: CancellationToken,
) {
    // However the task ends, its token reads as cancelled: nothing is armed.
    let _disarmed = token.clone().drop_guard();
    if armed.delegating
        && let (Some(session), Some(agent)) = (session.upgrade(), agent.upgrade())
    {
        economize(&session, &agent, &seed, &token).await;
    }
    let Some(mut plan) = armed.plan else {
        return;
    };
    loop {
        tokio::select! {
            _ = token.cancelled() => return,
            _ = tokio::time::sleep_until(plan.next) => {}
        }
        let (Some(session), Some(agent)) = (session.upgrade(), agent.upgrade()) else {
            return;
        };
        if agent.is_running() || !quiet(&session, &agent, &seed) {
            return;
        }
        match step(plan.mode, plan.idle_since.elapsed(), plan.warm_for) {
            Step::Stop => return,
            Step::Warm => {
                if Instant::now() >= plan.next + margin(plan.ttl) {
                    return;
                }
                let Some(usage) = warm::ping(&session, &agent, &seed, &token).await else {
                    return;
                };
                if !plan.schedule(&session, &agent, &seed, Some(usage)) {
                    return;
                }
            }
            Step::Compact => {
                compact(&session, &agent, &seed, &token).await;
                return;
            }
        }
    }
}

/// Nothing happened since the turn ended that makes the cache moot or the work
/// unsafe: session open, no stop, no queued work, same model, a conversation left.
/// Whether a turn holds the agent is the caller's half: compaction asks this again
/// once it holds the turn lock itself.
fn quiet(session: &Session, agent: &Agent, seed: &Seed) -> bool {
    !session.closed.load(std::sync::atomic::Ordering::SeqCst)
        && !agent.stop_requested()
        && agent.injections.is_empty()
        && agent.info.read().unwrap_or_else(|p| p.into_inner()).model == seed.agent_model
        && agent.compaction_generation() == seed.generation
        && !agent
            .history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .messages
            .is_empty()
}

/// Idle compaction under the turn lock. A message the user sends meanwhile finds
/// the turn claimed and queues as a steer; the unwind re-drives it, so nothing
/// races the rewrite and nothing is lost.
async fn compact(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    seed: &Seed,
    token: &CancellationToken,
) {
    // Looked up before the lock: the window does not need it.
    let ctx = &session.config.context;
    let window = crate::compaction::context_window(session, &seed.route);
    let floor = match ctx.idle.compact_min_tokens {
        0 => window / 2,
        configured => configured,
    };
    let Ok(turn_guard) = agent.turn_lock.try_lock() else {
        return;
    };
    let cancel = token.child_token();
    *agent.cancel.lock().unwrap_or_else(|p| p.into_inner()) = Some(cancel.clone());
    // A turn may have run (and disarmed this task) between the fire and the lock,
    // or a message may have queued: the snapshot this deadline was for is gone.
    if !cancel.is_cancelled() && quiet(session, agent, seed) {
        // In the provider's tokens, like the floor the user set and the prices the
        // summary route is chosen by.
        let tokens = crate::economy::context_now(agent, &seed.route, &seed.request);
        // Its summary calls are accounted where every compaction accounts them. The
        // freehand profile compacts only on overflow or when the model asks.
        if tokens >= floor && !crate::economy::is_freehand(session, agent) {
            match crate::compaction::compact_idle(
                session,
                agent,
                tokens,
                &seed.request,
                &seed.route,
                Some(&cancel),
            )
            .await
            {
                Ok(_) => {}
                Err(crate::CoreError::Provider(
                    pled_harness_provider::ProviderError::Cancelled,
                )) => {
                    log::debug!(
                        "idle compaction cancelled: session={} agent={}",
                        session.id,
                        agent.id()
                    );
                }
                Err(error) => {
                    log::warn!(
                        "idle compaction failed: session={} agent={}: {error}",
                        session.id,
                        agent.id()
                    );
                }
            }
        }
    }
    crate::turn::lifecycle::unwind_unclaimed_turn(session.clone(), agent.clone(), turn_guard).await;
}

/// The economy's decision for a main agent that ended its turn waiting for subagents
/// (`economy::evaluate::while_delegating`), under the turn lock: waits for the ending
/// turn to let go of it, and gives up if a new turn starts first (the token). A report
/// arriving meanwhile queues; the unwind re-drives it.
async fn economize(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    seed: &Seed,
    token: &CancellationToken,
) {
    let turn_guard = tokio::select! {
        _ = token.cancelled() => return,
        guard = agent.turn_lock.lock() => guard,
    };
    let cancel = token.child_token();
    *agent.cancel.lock().unwrap_or_else(|p| p.into_inner()) = Some(cancel.clone());
    if !cancel.is_cancelled() && quiet(session, agent, seed) {
        crate::economy::evaluate::while_delegating(
            session,
            agent,
            &seed.route,
            &seed.request,
            &cancel,
        )
        .await;
    }
    crate::turn::lifecycle::unwind_unclaimed_turn(session.clone(), agent.clone(), turn_guard).await;
}
