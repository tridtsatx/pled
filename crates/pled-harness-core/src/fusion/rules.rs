//! Who works: the rules that hand the work from the sidekick back to the lead.
//!
//! Pure on purpose — a [`Signal`] and the team's [`Standing`] in, a [`Handover`]
//! out — so the rules are tested without a session, and so a lightweight
//! classifier that switches the model in the middle of a task (the direction
//! Cognition took, left for later by the spec) has exactly one place to plug in:
//! another [`Decider`]. Nothing here reads a model's output beyond the
//! `RESULT:` marker the sidekick is told to end its report with.

/// Consecutive failed sidekick runs after which the lead takes the work over.
pub const SIDEKICK_MAX_FAILURES: u32 = 2;

/// How a sidekick run ended, as far as the rules can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Reported without `RESULT: failed`, including "partial": the lead reviews it.
    Done,
    /// The turn failed, or the report ends with `RESULT: failed`.
    Failed,
}

/// What just happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// The sidekick's run ended and its report is on its way to the lead.
    SidekickReported(Outcome),
    /// The sidekick is blocked in `ask_parent`.
    SidekickAsked,
    /// The lead's own context was compacted.
    LeadCompacted,
    /// The user sent a message.
    UserTurn,
}

/// The team's condition, as the rules need it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Standing {
    /// Failed sidekick runs in a row.
    pub failures: u32,
    /// Delegation is refused: the lead has the work until the user speaks again.
    pub lead_has_work: bool,
}

impl Standing {
    /// Fold `signal` into the counters; `decide` then sees the result.
    pub fn observe(&mut self, signal: Signal) {
        match signal {
            Signal::SidekickReported(Outcome::Done) => self.failures = 0,
            Signal::SidekickReported(Outcome::Failed) => self.failures += 1,
            Signal::UserTurn => *self = Self::default(),
            Signal::LeadCompacted => self.failures = 0,
            Signal::SidekickAsked => {}
        }
    }
}

/// Why the lead is being asked to act.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handover {
    /// Too many failed runs: the lead does the work itself.
    TakeOver { failures: u32 },
    /// The sidekick needs a decision only the lead (or the user) can make.
    Answer,
    /// The lead's context was rewritten: its plan may have lost detail.
    Replan,
}

/// The seam: rules today, a classifier tomorrow.
pub trait Decider: Send + Sync {
    fn decide(&self, standing: &Standing, signal: &Signal) -> Option<Handover>;
}

/// The built-in rules (spec 2026-12-09, F4): N failures, a question, a compaction.
#[derive(Clone, Copy, Debug)]
pub struct RuleDecider {
    pub max_failures: u32,
}

impl Default for RuleDecider {
    fn default() -> Self {
        Self {
            max_failures: SIDEKICK_MAX_FAILURES,
        }
    }
}

impl Decider for RuleDecider {
    fn decide(&self, standing: &Standing, signal: &Signal) -> Option<Handover> {
        match signal {
            Signal::SidekickReported(Outcome::Failed)
                if !standing.lead_has_work && standing.failures >= self.max_failures =>
            {
                Some(Handover::TakeOver {
                    failures: standing.failures,
                })
            }
            Signal::SidekickReported(_) => None,
            Signal::SidekickAsked => Some(Handover::Answer),
            Signal::LeadCompacted => Some(Handover::Replan),
            Signal::UserTurn => None,
        }
    }
}

impl Handover {
    /// What the lead is told, as a `<notice>` on its next step.
    pub fn notice(&self) -> String {
        match self {
            Handover::TakeOver { failures } => format!(
                "Fusion: the sidekick failed {failures} runs in a row. Delegation is paused \
                 until the user's next message: do the remaining work yourself, and \
                 say so in your answer if it changes the plan."
            ),
            Handover::Answer => "Fusion: the sidekick is blocked on a decision. Answer it with \
                 `delegate` (your message is the answer). If the question shows the subtask is \
                 wider than a sidekick should own, take that part yourself."
                .to_string(),
            Handover::Replan => "Fusion: your context was just compacted. Before delegating \
                 again, re-state the plan from the summary and check what the sidekick \
                 already did (`agent list`); the sidekick's own context is unchanged."
                .to_string(),
        }
    }
}
