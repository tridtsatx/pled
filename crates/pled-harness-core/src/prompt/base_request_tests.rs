//! The base request (static prompt, dynamic prompt, tool schemas) a fresh main agent sends,
//! per tier: what every request pays before the history. `print_base_request_breakdown`
//! with `--nocapture` prints it per section and per tool.

use std::sync::Arc;

use pled_harness_types::{ModelProfile, ModelTier, ToolDefinition, WebConfig};

use super::{DynamicContext, system_dynamic, system_static};

const TIERS: [ModelTier; 4] = [
    ModelTier::Frontier,
    ModelTier::Standard,
    ModelTier::Flash,
    ModelTier::Nano,
];

/// Chars of the base request each tier may send (wire JSON of the tools included). The
/// bench (2026-12-11) measured ~3.5 chars per token; oh-my-pi's base is ~7.5K tokens
/// (~26K chars). Before the lazy tools: 38.5K / 37.4K / 34.9K / 29.1K; now
/// 19.6K / 16.8K / 12.1K / 7.5K. A regression fuse: growing past it is a decision (raised 2026-12-24 for
/// grep `mode` and the never-poll-background-work rules; raised 2026-12-28 for `generate_image` and
/// `generate_video` lazy lines).
fn budget(tier: ModelTier) -> usize {
    match tier {
        ModelTier::Frontier => 20_400,
        ModelTier::Standard => 18_000,
        ModelTier::Flash => 13_100,
        ModelTier::Nano => 8_400,
    }
}

/// One tool as an OpenAI-style request carries it.
fn wire_chars(def: &ToolDefinition) -> usize {
    serde_json::json!({
        "type": "function",
        "function": {"name": def.name, "description": def.description, "parameters": def.input_schema},
    })
    .to_string()
    .len()
}

/// The daemon's builtins and skill tools (`wiring.rs`).
fn daemon_tools() -> pled_harness_tools::ToolRegistry {
    let mut all = pled_harness_tools::builtin::builtin_tools(&WebConfig::default());
    all.register(Arc::new(
        pled_harness_tools::builtin::skill::SkillTool::default(),
    ));
    all.register(Arc::new(pled_harness_tools::builtin::SkillSearchTool::new(
        Arc::default(),
    )));
    all
}

struct Base {
    stat: &'static str,
    dynamic: String,
    environment: String,
    defs: Vec<ToolDefinition>,
}

impl Base {
    fn tools(&self) -> usize {
        self.defs.iter().map(wire_chars).sum()
    }

    fn total(&self) -> usize {
        self.stat.len() + self.dynamic.len() + self.environment.len() + self.tools()
    }
}

/// The main agent's base request on `tier`, its tools narrowed the way
/// `Session::offered_tools` narrows them.
fn base(tier: ModelTier) -> Base {
    let profile = ModelProfile::builtin(tier);
    let main = pled_harness_tools::orchestrator_tools(&daemon_tools(), false)
        .without(pled_harness_tools::builtin::set_effort::NAME);
    let defs = crate::profile::offered(main, &profile).definitions();
    // Not in the system prompt any more, but still in every request: the history's
    // first `<state_update>` (`state_update::compose`).
    let environment = format!(
        "<state_update>\n{}\n</state_update>",
        super::environment(
            std::path::Path::new("/tmp/bench/work"),
            Some("main"),
            "2026-12-11"
        )
    );
    let dynamic = system_dynamic(&DynamicContext {
        instructions: None,
        is_subagent: false,
        skills: &pled_harness_skills::SkillListing::default(),
        skills_enabled: true,
        agent_kinds: None,
        mcp_index: None,
        tools: &defs,
        provider: super::prompt_tests::native_provider(),
        edit: profile.edit,
    });
    Base {
        stat: system_static(profile.prompt),
        dynamic,
        environment,
        defs,
    }
}

#[test]
fn every_tier_fits_its_base_request_budget_and_shrinks_down_the_tiers() {
    let totals: Vec<usize> = TIERS.iter().map(|tier| base(*tier).total()).collect();
    for (tier, total) in TIERS.iter().zip(&totals) {
        assert!(*total <= budget(*tier), "{tier:?}: {total} chars");
    }
    // Frontier defaults to Freehand (bash + context only), which is smaller than Standard.
    // The full-tool tiers [Standard, Flash, Nano] still shrink monotonically.
    assert!(
        totals[0] < totals[1],
        "Frontier (Freehand) should be smaller than Standard: {totals:?}"
    );
    assert!(
        totals[1..].windows(2).all(|pair| pair[0] > pair[1]),
        "{totals:?}"
    );
}

/// Every name a variant makes lazy is a tool the daemon registers: a typo would
/// silently send the tool with its full schema.
#[test]
fn every_lazy_name_is_a_registered_tool() {
    let all = daemon_tools();
    let nano = ModelProfile::builtin(ModelTier::Nano);
    for name in super::lazy_tools(nano.prompt) {
        assert!(all.get(name).is_some(), "{name}");
    }
}

/// Reading, searching, writing and the shell always go with their own schema.
#[test]
fn the_core_tools_are_never_lazy() {
    for tier in TIERS {
        let profile = ModelProfile::builtin(tier);
        let names: Vec<String> = base(tier).defs.into_iter().map(|d| d.name).collect();
        if profile.prompt.is_freehand() {
            for core in ["bash", "context"] {
                assert!(names.iter().any(|n| n == core), "{tier:?}: {core}");
            }
            assert!(
                !names
                    .iter()
                    .any(|n| n == pled_harness_tools::builtin::lazy::NAME),
                "{tier:?}"
            );
            continue;
        }
        for core in ["read", "write", "bash", "grep", "glob"] {
            assert!(names.iter().any(|n| n == core), "{tier:?}: {core}");
        }
        assert!(
            names
                .iter()
                .any(|n| n == pled_harness_tools::builtin::lazy::NAME),
            "{tier:?}"
        );
    }
}

#[test]
fn print_base_request_breakdown() {
    for tier in TIERS {
        let profile = ModelProfile::builtin(tier);
        let base = base(tier);
        eprintln!(
            "== {tier:?} ({:?}): static {} dynamic {} environment {} tools {} ({} definitions) \
             total {} chars",
            profile.prompt,
            base.stat.len(),
            base.dynamic.len(),
            base.environment.len(),
            base.tools(),
            base.defs.len(),
            base.total()
        );
        for section in base.dynamic.split("\n## ") {
            let title = section.lines().next().unwrap_or("");
            eprintln!("   dyn  {:>6}  {title}", section.len());
        }
        for def in &base.defs {
            eprintln!(
                "   tool {:>6}  {:<16} desc {:>5} schema {:>5}",
                wire_chars(def),
                def.name,
                def.description.len(),
                def.input_schema.to_string().len()
            );
        }
    }
    // The tool tax: each tool's own definition (what it costs eager) and its line in the
    // dispatcher (what it costs lazy), per tier.
    let all = pled_harness_tools::orchestrator_tools(&daemon_tools(), false);
    for tier in TIERS {
        let profile = ModelProfile::builtin(tier);
        let base = base(tier);
        let dispatcher = base
            .defs
            .iter()
            .find(|d| d.name == pled_harness_tools::builtin::lazy::NAME);
        eprintln!(
            "== {tier:?} lazy lines (wire chars of the whole dispatcher: {}):",
            dispatcher.map_or(0, wire_chars)
        );
        for name in super::lazy_tools(profile.prompt) {
            let eager = all.get(name).map_or(0, |t| wire_chars(&t.definition()));
            let line = dispatcher
                .and_then(|d| {
                    d.description
                        .lines()
                        .find(|l| l.starts_with(&format!("- {name}(")))
                })
                .map_or(0, str::len);
            eprintln!("   lazy {name:<16} eager {eager:>5} line {line:>4}");
        }
    }
    let nano = base(ModelTier::Nano);
    if let Some(dispatcher) = nano
        .defs
        .iter()
        .find(|d| d.name == pled_harness_tools::builtin::lazy::NAME)
    {
        eprintln!("== Nano dispatcher:\n{}", dispatcher.description);
    }
}
