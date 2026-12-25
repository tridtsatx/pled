//! `<state_update>`: what changed since the model last looked, appended to the
//! END of the history instead of being rewritten into the system prompt.
//!
//! The provider caches the prompt prefix, so anything that lives before the
//! history and changes — the permission mode, the plan, the date — rereads the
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
//! mode nor the plan.
//!
//! Each agent retains at most one bounded CLI index beyond the frozen prompt.
//! Unchanged steps compare revisions without loading or serializing schemas.

use std::sync::Arc;

use pled_harness_mcp::cli_index::{render_index, render_unavailable};
use pled_harness_types::{Message, MessageKind, Mode, Plan, PlanStatus};

use crate::agent::Agent;
use crate::prompt::FrozenPrompt;
use crate::session::Session;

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
    beginner_mode: bool,
    plan_version: u64,
    date: String,
    /// The environment block (`prompt::environment`) is in this generation's history.
    environment: bool,
    /// None until the first change from the frozen prompt.
    mcp: Option<McpAvailability>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct McpAvailability {
    revision: u64,
    bash: bool,
    index: Option<String>,
}

impl Announced {
    /// The state a model holds with no update in sight: it assumes `build`
    /// (the static prompt says so), knows no plan and has not been told its
    /// environment, the date included.
    fn baseline(generation: u64, plan_version: u64) -> Self {
        Self {
            generation,
            mode: Mode::Build,
            beginner_mode: false,
            plan_version,
            date: String::new(),
            environment: false,
            mcp: None,
        }
    }
}

/// Until the first update the model knows only the frozen index, and only
/// when offered bash. An empty replacement retracts earlier CLI hints.
fn mcp_change(
    session: &Session,
    frozen: &FrozenPrompt,
    announced: &mut Announced,
    bash: bool,
) -> Option<McpAvailability> {
    let revision = session.mcp.cli_revision();
    let (seen_revision, seen_bash, seen_index) = match &announced.mcp {
        Some(seen) => (seen.revision, seen.bash, &seen.index),
        None => (frozen.mcp_revision, true, &frozen.mcp_index),
    };
    if revision == seen_revision && bash == seen_bash {
        return None;
    }
    let servers = session.mcp.cli_servers_cached();
    let index = if bash {
        render_index(&servers)
    } else {
        render_unavailable(&servers)
    };
    let current = McpAvailability {
        revision,
        bash,
        index,
    };
    if current.index == *seen_index {
        // A refresh can leave the visible index unchanged.
        announced.mcp = Some(current);
        return None;
    }
    Some(current)
}

/// The date as the model reads it in the environment block.
fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn beginner_mode_line(enabled: bool) -> &'static str {
    if enabled {
        "User mode: beginner. The user is a beginner in programming and technical topics: \
         when dealing with code, tools, terminal commands, errors, or architecture, explain \
         in plain everyday language without unexplained jargon, keep technical steps simple \
         and friendly, and avoid overwhelming them. In normal everyday (non-coding) \
         conversation, communicate completely naturally as usual."
    } else {
        "User mode: standard (beginner mode off). Resume normal technical communication."
    }
}

fn mode_line(mode: Mode, freehand: bool) -> &'static str {
    match mode {
        Mode::Build => "Mode: build. Edits and non-trivial commands ask the user first.",
        Mode::Auto => {
            "Mode: auto. Edits and low-risk commands run without asking; riskier ones still ask."
        }
        Mode::Plan if freehand => {
            "Mode: plan. Only read-only `bash` commands run; nothing is edited."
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
        let progress = match item.status {
            PlanStatus::Active => match item.progress {
                Some(p) => format!(" ({p}%)"),
                None => String::new(),
            },
            PlanStatus::Done | PlanStatus::Pending | PlanStatus::Cancelled => String::new(),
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
    session: Option<(Mode, &Plan, bool)>,
    date: &str,
    mcp: Option<&McpAvailability>,
    freehand: bool,
) -> Option<String> {
    let mut sections = Vec::new();
    if !announced.environment {
        sections.push(environment.to_string());
    }
    if let Some((mode, _, _)) = session
        && mode != announced.mode
    {
        sections.push(mode_line(mode, freehand).to_string());
    }
    if let Some((_, _, beginner_mode)) = session
        && beginner_mode != announced.beginner_mode
    {
        sections.push(beginner_mode_line(beginner_mode).to_string());
    }
    if announced.environment && date != announced.date {
        sections.push(format!("Date: {date}."));
    }
    if let Some((_, plan, _)) = session
        && plan.version != announced.plan_version
    {
        sections.push(plan_section(plan));
    }
    if let Some(current) = mcp {
        let index = current.index.as_deref().unwrap_or("none.");
        sections.push(format!("MCP CLI servers now: {}", index.trim_end()));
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
/// plan or the date moved since the model was last told. A store that refuses
/// the message leaves the baseline alone, so the next step tries again; the
/// step itself goes on without it.
pub(crate) async fn sync(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    frozen: &FrozenPrompt,
    bash: bool,
) {
    let main = agent.id().is_main();
    let freehand = session.profile_pin(agent).prompt.is_freehand();
    let generation = agent.compaction_generation();
    let (mode, cwd) = {
        let meta = session.meta.read().unwrap_or_else(|p| p.into_inner());
        (meta.mode, meta.cwd.clone())
    };
    let beginner_mode = session
        .beginner_mode
        .load(std::sync::atomic::Ordering::Relaxed);
    let plan = session
        .plan
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .clone();
    let date = today();
    let environment = crate::prompt::environment(&cwd, frozen.cache.git_branch.as_deref(), &date);
    let owes_environment = agent
        .announced
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .is_none_or(|announced| announced.generation != generation || !announced.environment);
    // A history copied from another agent (a fork, a detached turn), reloaded on resume
    // or kept through a compaction may carry it already: the model reads it there.
    let carried = if owes_environment {
        carried_environment_date(agent)
    } else {
        None
    };
    let (text, mcp) = {
        let mut slot = agent.announced.lock().unwrap_or_else(|p| p.into_inner());
        let announced = slot.get_or_insert_with(|| {
            // A new agent: the plan a resumed session carries was never shown
            // to this process's model, so it is owed (version 0 = none yet).
            Announced::baseline(generation, 0)
        });
        if announced.generation != generation {
            // The history was rewritten: the plan rides in the summary's pinned
            // section as of now; the environment and the mode must be said again.
            *announced = Announced::baseline(generation, plan.version);
        }
        if let Some(carried_date) = carried {
            announced.environment = true;
            announced.date = carried_date;
        }
        let mcp = mcp_change(session, frozen, announced, bash);
        let text = compose(
            announced,
            &environment,
            main.then_some((mode, &plan, beginner_mode)),
            &date,
            mcp.as_ref(),
            freehand,
        );
        (text, mcp)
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
        if let Some(current) = mcp {
            announced.mcp = Some(current);
        }
        if main {
            announced.mode = mode;
            announced.beginner_mode = beginner_mode;
            announced.plan_version = plan.version;
        }
    }
}
