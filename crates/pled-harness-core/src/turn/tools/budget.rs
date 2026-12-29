//! The per-turn ledger of tool calls: what the turn has polled (anti-poll guard).
//! There is no cap on the number of calls a turn may make.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

use pled_harness_types::{AgentId, SessionId, TurnId};

use crate::agent::Agent;
use crate::session::Session;

mod poll;

pub(in crate::turn::tools) use poll::STILL_RUNNING_REMINDER;
pub(in crate::turn::tools) use poll::step_signature;
use poll::{LiveWork, PollState, SessionWork};

/// Turns whose ledger is still held, before the oldest is dropped.
/// Dropping an entry only costs that turn its poll history (it restarts from
/// zero), never its lock — the map is a ledger, not a guard.
const MAX_TRACKED_TURN_BUDGETS: usize = 1024;

#[derive(Default)]
pub(super) struct TurnBudget {
    /// What the turn has polled; evicted with the ledger.
    polls: Mutex<PollState>,
}

/// A turn's ledger. It lives for the turn: a new turn of the same agent gets a
/// fresh one, and the old one is dropped the moment that agent dispatches again.
struct BudgetedTurn {
    budget: Arc<TurnBudget>,
    created: u64,
}

type TurnBudgetKey = (SessionId, AgentId, Option<TurnId>);

static TURN_BUDGETS: LazyLock<Mutex<HashMap<TurnBudgetKey, BudgetedTurn>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static TURN_BUDGET_SEQUENCE: AtomicU64 = AtomicU64::new(0);

impl TurnBudget {
    /// Start a new model step's dispatch batch so idle no-ops coalesce per step
    /// and repeated identical steps are detected.
    pub(super) fn begin_step(&self, step_sig: Option<u64>) {
        self.polls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .begin_step(step_sig);
    }

    /// The anti-poll and anti-spin guard (see `poll`): `Ok(true)` for an allowed
    /// status call on work that is still running (its result carries a reminder),
    /// `Err` with the refusal for a poll, sleep loop, no-op, or repeated call.
    pub(super) fn check_poll(
        &self,
        session: &Session,
        agent: &Agent,
        name: &str,
        input: &serde_json::Value,
    ) -> Result<bool, String> {
        let world = SessionWork { session, agent };
        let call = poll::classify(name, input, &world);
        self.admit_poll(call, world.has_wake_source(), Instant::now())
    }

    fn admit_poll(
        &self,
        call: poll::PollCall,
        has_wake_source: bool,
        now: Instant,
    ) -> Result<bool, String> {
        self.polls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .admit(call, has_wake_source, now)
    }

    /// The model keeps polling work that is running and ignores the refusals:
    /// the turn should end so the work's end wakes it.
    pub(super) fn should_force_sleep(&self) -> bool {
        self.polls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .should_force_sleep()
    }

    /// The model keeps spinning on idle no-ops or identical calls with no wake source.
    pub(super) fn should_stop_spin(&self) -> bool {
        self.polls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .should_stop_spin()
    }
}

#[cfg(test)]
#[path = "budget_tests.rs"]
mod budget_tests;

/// The ledger of the turn this dispatch belongs to. The agent's
/// current turn id is the epoch: a fresh id means a fresh ledger, and a
/// dispatch outside a turn (only tests do that) gets one of its own.
pub(super) fn turn_budget(session: &Session, agent: &Agent) -> Arc<TurnBudget> {
    let key = (session.id.clone(), agent.id(), agent.current_turn());
    let mut budgets = TURN_BUDGETS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    budgets.retain(|held, _| held.0 != key.0 || held.1 != key.1 || held.2 == key.2);
    if let Some(held) = budgets.get(&key) {
        return Arc::clone(&held.budget);
    }
    let budget = Arc::new(TurnBudget::default());
    budgets.insert(
        key,
        BudgetedTurn {
            budget: Arc::clone(&budget),
            created: TURN_BUDGET_SEQUENCE.fetch_add(1, Ordering::Relaxed),
        },
    );
    while budgets.len() > MAX_TRACKED_TURN_BUDGETS {
        let Some(oldest) = budgets
            .iter()
            .min_by_key(|(_, held)| held.created)
            .map(|(held, _)| held.clone())
        else {
            break;
        };
        budgets.remove(&oldest);
    }
    budget
}
