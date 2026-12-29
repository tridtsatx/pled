//! Built-in tools (spec §7). Each module owns one tool: name, description (prompt
//! text the model sees — keep it short and precise), schema, kind, and `call`.
//!
//! Shared conventions:
//! - every schema is an object; `intent` is added centrally;
//! - a tool returns what it produced: the model-visible cut (head + tail to
//!   `[context] tool_output_cap_chars`, its marker naming the dropped size) is made
//!   once, by the turn loop, for every tool, and no argument lifts it. A tool
//!   still shapes its own output where that is a feature (`read` pages by line,
//!   `batch` splits a budget between its operations);
//! - paths are resolved with `ctx.resolve`; the shared walk does not follow
//!   symlinks; writes outside `ctx.cwd` require permission even in Auto mode
//!   (spec §6.3 "writes stay inside cwd").

pub mod agent;
mod agent_models;
pub mod ask_parent;
pub mod ask_question;
pub mod bash;
pub(crate) mod bash_compact;
pub mod batch;
pub mod bg;
pub mod context;
pub mod delegate;
pub mod edit;
mod edit_fuzzy;
mod edit_glob;
mod edit_match;
mod edit_regex;
mod edit_replace;
mod edit_teach;
pub mod generate_image;
pub mod generate_video;
pub mod glob;
pub mod grep;
pub(crate) mod helpers;
mod in_process;
mod landing;
pub mod lazy;
pub mod legacy;
pub mod ls;
pub mod mcp;
pub mod memory;
mod memory_render;
pub mod multi_edit;
pub mod plan;
pub mod plugin;
pub mod read;
mod read_image;
mod read_office;
pub mod read_outline;
mod read_pdf;
pub mod report_status;
pub mod schedule;
pub mod set_effort;
pub mod skill;
pub mod skill_search;
pub mod symbols;
pub mod webfetch;
pub mod websearch;
pub mod write;

pub use landing::settle_writes;
pub use skill::SkillTool;
pub use skill_search::SkillSearchTool;

use std::sync::Arc;

use pled_harness_types::{ReadConfig, WebConfig};

use crate::Tool;
use crate::registry::ToolRegistry;

/// Every built-in tool, in registration order (the hidden `multi_edit`, see
/// [`legacy::HIDDEN`], included), with `read` carrying the `[read]` settings. One list, one entry per name: a second `read` registered over the
/// first (the daemon used to do exactly that) is a replaced tool, and the registry
/// warns about it.
pub fn builtin_tool_list(web: &WebConfig, read: &ReadConfig) -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(read_outline::ConfiguredRead::new(read.clone())),
        Arc::new(write::WriteTool),
        Arc::new(edit::EditTool),
        Arc::new(multi_edit::MultiEditTool),
        Arc::new(bash::BashTool::default()),
        Arc::new(ask_question::AskQuestionTool::default()),
        Arc::new(bg::BgTool::default()),
        Arc::new(schedule::CronTool::default()),
        Arc::new(schedule::MonitorTool::default()),
        Arc::new(grep::GrepTool::default()),
        Arc::new(glob::GlobTool::default()),
        Arc::new(ls::LsTool::default()),
        Arc::new(symbols::SymbolsTool::default()),
        Arc::new(plan::PlanTool::default()),
        Arc::new(context::ContextTool::default()),
        Arc::new(agent::AgentTool),
        Arc::new(webfetch::WebFetchTool::default()),
        Arc::new(websearch::WebSearchTool::with_config(web.clone())),
        Arc::new(report_status::ReportStatusTool::default()),
        Arc::new(set_effort::SetEffortTool::default()),
        Arc::new(ask_parent::AskParentTool::default()),
        Arc::new(delegate::DelegateTool::default()),
        Arc::new(memory::MemoryTool::default()),
        Arc::new(batch::BatchTool::default()),
        Arc::new(generate_image::GenerateImageTool::default()),
        Arc::new(generate_video::GenerateVideoTool::default()),
    ]
}

/// All built-in tools with default settings. MCP tools are added per session by
/// the core. `web` configures `websearch` (default result count, request timeout).
pub fn builtin_tools(web: &WebConfig) -> ToolRegistry {
    builtin_tools_with(web, &ReadConfig::default())
}

/// [`builtin_tools`] with the user's `[read]` settings (outline threshold).
pub fn builtin_tools_with(web: &WebConfig, read: &ReadConfig) -> ToolRegistry {
    builtin_tool_list(web, read)
        .into_iter()
        .fold(ToolRegistry::new(), ToolRegistry::with)
}

/// The tools that talk to the agent that spawned the caller. A subagent always
/// gets them (they are its only channel back); the orchestrator never does.
pub const SUBAGENT_ONLY: &[&str] = &[report_status::NAME, ask_parent::NAME];

/// Tools only a Fusion lead has (`delegate`): kept out of every other session's
/// schema list, since each tool schema is re-sent on every step.
pub const FUSION_ONLY: &[&str] = &[delegate::NAME];

/// What the freehand profile offers out of `all` (the agent's own registry, so a subagent
/// kind that was denied `bash` stays without it): `bash` and `context`, each in its
/// freehand wording, plus the subagent's channel back to its orchestrator
/// ([`SUBAGENT_ONLY`], which `all` holds only for a subagent) and a Fusion lead's
/// [`FUSION_ONLY`] tools (`delegate`, which `all` holds only for a Fusion lead).
/// Everything else — file tools, `agent`, `plan`, `ask_question`, MCP and plugin tools —
/// is left out; the model reaches files and MCP servers through `bash`.
pub fn freehand_tools(all: &ToolRegistry) -> ToolRegistry {
    let mut out = all.subset(SUBAGENT_ONLY.iter().chain(FUSION_ONLY).copied());
    for tool in [bash::BashTool::freehand(), context::ContextTool::freehand()] {
        if all.get(tool.name()).is_some() {
            out.register(tool);
        }
    }
    out
}

/// Tool names a subagent gets by default: everything except `agent` (depth 1) and
/// the lead's own [`FUSION_ONLY`] tools.
pub fn subagent_tool_names(all: &ToolRegistry) -> Vec<String> {
    all.names()
        .filter(|name| *name != agent::NAME && !FUSION_ONLY.contains(name))
        .map(str::to_string)
        .collect()
}

/// The orchestrator's set: everything except [`SUBAGENT_ONLY`], and except
/// [`FUSION_ONLY`] unless the session runs in Fusion mode.
pub fn orchestrator_tools(all: &ToolRegistry, fusion: bool) -> ToolRegistry {
    all.subset(
        all.names().filter(|name| {
            !SUBAGENT_ONLY.contains(name) && (fusion || !FUSION_ONLY.contains(name))
        }),
    )
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod mod_tests;
