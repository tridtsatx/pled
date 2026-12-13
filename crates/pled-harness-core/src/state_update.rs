//! `<state_update>`: what changed since the model last looked, appended to the
//! END of the history instead of being rewritten into the system prompt.
//!
//! The provider caches the prompt prefix, so anything that lives before the
//! history and changes — the mode, plan, date or MCP CLI index — rereads the
//! whole history at full price. Here a change is one short message after the
//! last one: the history only grows and the cached prefix keeps hitting. Old
//! updates stay where they are until the next compaction, which folds them away
//! (the plan then rides in the summary's pinned section; the mode is announced
//! again on the first step after it).
//!
//! The first update of every history (each compaction generation, every agent)
//! carries the environment (`prompt::environment`: working directory, branch,
//! date): kept out of the system prompt, it does not break the provider's cache
//! of the prompt and tool schemas across sessions, projects and days. The mode,
//! the plan and later dates go to the main agent only: subagents neither own the
//! mode nor the plan. CLI index replacements reach every agent; without
//! `bash` they name unavailable servers instead of suggesting commands.
//!
//! Cost when nothing changed: mode, plan and MCP revision compares and one
//! date format per model step. No timers; [`Announced`] keeps one bounded CLI
//! index per agent, rebuilt only after the pool changes.

use std::sync::Arc;

use pled_harness_types::{Message, MessageKind, Mode, Plan, PlanStatus};

use crate::agent::Agent;
use crate::prompt::FrozenPrompt;
use crate::session::Session;
use crate::turn::system;

#[cfg(test)]
#[path = "state_update_tests.rs"]
mod state_update_tests;

/// Plan items listed in one update (the `plan` tool stores at most 20).
const MAX_PLAN_LINES: usize = 20;
/// Characters of one plan item in an update (the tool allows 500).
const PLAN_ITEM_CHARS: usize = 200;

/// What the model can currently see about the session, per compaction
/// generation. A generation change means the history was rewritten: updates
/// before it are gone or summarized, so the baseline starts over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Announced {
    generation: u64,
    mode: Mode,
    plan_version: u64,
    date: String,
    /// The environment block (`prompt::environment`) is in this generation's history.
    environment: bool,
    mcp_index: String,
    /// Pool revision and whether the request actually offered `bash`.
    mcp_index_revision: Option<(u64, bool)>,
}

impl Announced {
    /// With no update in sight the model assumes `build`, knows no plan or
    /// environment, and sees only the frozen prompt's CLI index.
    fn baseline(generation: u64, plan_version: u64, mcp_index: &str) -> Self {
        Self {
            generation,
            mode: Mode::Build,
            plan_version,
            date: String::new(),
            environment: false,
            mcp_index: mcp_index.to_string(),
            mcp_index_revision: None,
        }
    }
}

/// The date as the model reads it in the environment block.
fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn mode_line(mode: Mode) -> &'static str {
    match mode {
        Mode::Build => "Mode: build. Edits and non-trivial commands ask the user first.",
        Mode::Auto => {
            "Mode: auto. Edits and low-risk commands run without asking; riskier ones still ask."
        }
        Mode::Plan => {
            "Mode: plan. Only read-only tools, read-only `bash`, the network tools and `plan` \
             run; nothing is edited."
        }
        Mode::Bypass => "Mode: bypass. Nothing asks the user except the catastrophic deny.",
    }
}

/// The plan as one update section: bounded by [`MAX_PLAN_LINES`] and
/// [`PLAN_ITEM_CHARS`], so a long plan never makes a long message.
fn plan_section(plan: &Plan) -> String {
    if plan.is_empty() {
        return "Plan: cleared.".to_string();
    }
    let mut out = format!("Plan ({} of {} done):", plan.done(), plan.total());
    for item in plan.items.iter().take(MAX_PLAN_LINES) {
        let mark = match item.status {
            PlanStatus::Done => "[x]",
            PlanStatus::Active => "[*]",
            PlanStatus::Pending => "[ ]",
            PlanStatus::Cancelled => "[-]",
        };
        let progress = match (item.status, item.progress) {
            (PlanStatus::Active, Some(p)) => format!(" ({p}%)"),
            _ => String::new(),
        };
        let content: String = item.content.chars().take(PLAN_ITEM_CHARS).collect();
        out.push_str(&format!("\n{mark}{progress} {}: {content}", item.id));
    }
    if let Some(rest) = plan
        .items
        .len()
        .checked_sub(MAX_PLAN_LINES)
        .filter(|n| *n > 0)
    {
        out.push_str(&format!("\n… {rest} more items; `plan get` lists them all"));
    }
    out
}

/// The update owed for `now` against `announced`, or `None` when the model is
/// up to date. `environment` is the block a history starts with (it carries the
/// date); `session` is the mode and plan, which only the main agent is told
/// about. Pure: the state in, the text out.
fn compose(
    announced: &Announced,
    environment: &str,
    session: Option<(Mode, &Plan)>,
    date: &str,
    mcp_index: Option<&str>,
) -> Option<String> {
    let mut sections = Vec::new();
    if !announced.environment {
        sections.push(environment.to_string());
    }
    if let Some((mode, _)) = session
        && mode != announced.mode
    {
        sections.push(mode_line(mode).to_string());
    }
    if announced.environment && date != announced.date {
        sections.push(format!("Date: {date}."));
    }
    if let Some((_, plan)) = session
        && plan.version != announced.plan_version
    {
        sections.push(plan_section(plan));
    }
    if let Some(index) = mcp_index
        && index != announced.mcp_index
    {
        sections.push(system::mcp_index_update(index));
    }
    (!sections.is_empty())
        .then(|| format!("<state_update>\n{}\n</state_update>", sections.join("\n")))
}

impl Agent {
    /// The main agent just ran `plan` itself: its tool result already showed
    /// the plan at `version`, an update would only repeat it.
    pub(crate) fn note_plan_seen(&self, version: u64) {
        if let Some(announced) = self
            .announced
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_mut()
        {
            announced.plan_version = version;
        }
    }
}

/// How every update that opens with the environment starts (`compose` puts it first).
const ENVIRONMENT_MARK: &str = "<state_update>\nWorking directory: ";

/// The date of the newest environment update in `agent`'s history, if it has one.
fn carried_environment_date(agent: &Agent) -> Option<String> {
    let history = agent.history.lock().unwrap_or_else(|p| p.into_inner());
    history
        .messages
        .iter()
        .rev()
        .filter(|message| message.meta.kind == MessageKind::SystemReminder)
        .map(|message| message.text())
        .find(|text| text.starts_with(ENVIRONMENT_MARK))
        .map(|text| {
            text.split("\nDate: ")
                .nth(1)
                .and_then(|rest| rest.split('.').next())
                .unwrap_or_default()
                .to_string()
        })
}

/// Before a request: append a `<state_update>` with the environment when the
/// history does not carry it yet, and, for the main agent, when the mode, the
/// plan or date moved. A changed CLI index replaces the old one for every agent.
/// A store that refuses the message leaves the baseline alone, so the next
/// step tries again; the step itself goes on without it.
pub(crate) async fn sync(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    frozen: &FrozenPrompt,
    bash: bool,
) {
    let main = agent.id().is_main();
    let generation = agent.compaction_generation();
    let (mode, cwd) = {
        let meta = session.meta.read().unwrap_or_else(|p| p.into_inner());
        (meta.mode, meta.cwd.clone())
    };
    let plan = session
        .plan
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .clone();
    let date = today();
    let environment = crate::prompt::environment(&cwd, frozen.cache.git_branch.as_deref(), &date);
    let revision = (session.mcp.cli_index_revision(), bash);
    let (owes_environment, new_generation, refresh_index) = {
        let slot = agent.announced.lock().unwrap_or_else(|p| p.into_inner());
        let new_generation = slot
            .as_ref()
            .is_none_or(|announced| announced.generation != generation);
        (
            new_generation
                || slot
                    .as_ref()
                    .is_some_and(|announced| !announced.environment),
            new_generation,
            new_generation
                || slot
                    .as_ref()
                    .is_some_and(|announced| announced.mcp_index_revision != Some(revision)),
        )
    };
    let carried_index = new_generation
        .then(|| system::carried_mcp_index(agent))
        .flatten();
    let prefix_current = new_generation
        && carried_index.is_none()
        && revision.0 == frozen.mcp_revision
        && (bash || frozen.mcp_index.is_none());
    let mcp_index =
        (refresh_index && !prefix_current).then(|| system::current_mcp_index(session, bash));
    let initial_index = if new_generation && bash {
        frozen
            .mcp_index
            .as_deref()
            .unwrap_or(system::EMPTY_MCP_INDEX)
    } else {
        system::EMPTY_MCP_INDEX
    };
    // A history copied from another agent (a fork, a detached turn), reloaded on resume
    // or kept through a compaction may carry it already: the model reads it there.
    let carried = if owes_environment {
        carried_environment_date(agent)
    } else {
        None
    };
    let text = {
        let mut slot = agent.announced.lock().unwrap_or_else(|p| p.into_inner());
        let announced = slot.get_or_insert_with(|| {
            // A new agent: the plan a resumed session carries was never shown
            // to this process's model, so it is owed (version 0 = none yet).
            Announced::baseline(generation, 0, initial_index)
        });
        if announced.generation != generation {
            // The history was rewritten: the plan rides in the summary's pinned
            // section as of now; the environment and the mode must be said again.
            *announced = Announced::baseline(generation, plan.version, initial_index);
        }
        if let Some(carried_date) = carried {
            announced.environment = true;
            announced.date = carried_date;
        }
        if let Some(index) = carried_index {
            announced.mcp_index = index;
        }
        let text = compose(
            announced,
            &environment,
            main.then_some((mode, &plan)),
            &date,
            mcp_index.as_deref(),
        );
        if text.is_none() {
            announced.mcp_index_revision = Some(revision);
        }
        text
    };
    let Some(text) = text else {
        return;
    };
    let message = Message::user(text)
        .with_kind(MessageKind::SystemReminder)
        .hidden();
    if let Err(error) = crate::turn::persist_history_message(session, agent, message).await {
        log::warn!(
            "state update not delivered: session={} agent={}: {error}",
            session.id,
            agent.id()
        );
        return;
    }
    let mut slot = agent.announced.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(announced) = slot.as_mut()
        && announced.generation == generation
    {
        announced.environment = true;
        announced.date = date;
        announced.mcp_index_revision = Some(revision);
        if let Some(index) = mcp_index {
            announced.mcp_index = index;
        }
        if main {
            announced.mode = mode;
            announced.plan_version = plan.version;
        }
    }
}
