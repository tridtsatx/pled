//! The sidekick's standing brief and the bounds on what travels between the two.
//!
//! Everything the sidekick says to the lead lands in the lead's context for the
//! rest of the session, so it is capped here (spec §6.4): the report at
//! [`REPORT_CAP_CHARS`], tighter than the generic injection cap because a lead
//! that delegates often would otherwise spend its window on reports.

use pled_harness_types::{ModelRoute, truncate_head_tail};

use super::rules::Outcome;

/// Longest sidekick report kept for the lead, in chars; head and tail survive.
pub const REPORT_CAP_CHARS: usize = 6_000;

/// Longest delegated task, in chars: the same limit `agent send` has.
pub const TASK_CAP_CHARS: usize = 4_000;

/// The marker the sidekick ends its report with.
const RESULT_PREFIX: &str = "RESULT:";

/// The first message of the sidekick's history: who it works for and the
/// contract of the pair. The task follows it in the same message, so the brief
/// is part of the cached prefix of every later turn.
pub fn sidekick_prompt(lead: &ModelRoute, task: &str) -> String {
    format!(
        "You are the sidekick of a Fusion pair. The lead ({lead}) plans, delegates narrow \
         subtasks and reviews; you do the legwork inside each subtask: explore the code, \
         implement the change, run scoped tests.\n\
         - You stay for the whole session: later subtasks arrive as `<orchestrator_message>`, \
         so keep what you have already read in mind instead of exploring it again.\n\
         - Stay inside the subtask. Do not redesign, widen the scope, or touch unrelated files.\n\
         - When you need a decision that is not yours (ambiguous requirement, API choice, a \
         scope larger than described), call `ask_parent` with one short question rather \
         than guessing.\n\
         - Finish with a short report: what changed (files), test results, open issues. Keep \
         it under 300 words; the lead reads every word of it. Its last line is \
         `RESULT: done`, `RESULT: partial` or `RESULT: failed`.\n\n\
         Subtask:\n{task}"
    )
}

/// What the lead gets of a sidekick's final message, and how the run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub text: String,
    pub outcome: Outcome,
}

/// Bound a sidekick's final `answer` and classify the run. `turn_failed` is a
/// turn that broke (provider error, loop failure) whatever it managed to say;
/// otherwise the outcome is `Failed` only when the report says so itself.
pub fn bound_report(answer: &str, turn_failed: bool, injection_cap: usize) -> Report {
    let outcome = if turn_failed || declared_failed(answer) {
        Outcome::Failed
    } else {
        Outcome::Done
    };
    Report {
        text: truncate_head_tail(answer, REPORT_CAP_CHARS.min(injection_cap)),
        outcome,
    }
}

/// Whether the last non-empty line is `RESULT: failed`.
fn declared_failed(answer: &str) -> bool {
    answer
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .and_then(|line| line.strip_prefix(RESULT_PREFIX))
        .is_some_and(|verdict| verdict.trim().eq_ignore_ascii_case("failed"))
}
