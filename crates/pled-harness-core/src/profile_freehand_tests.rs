//! The freehand profile: its tool set and prompt, and that only an overflow compacts.

use pled_harness_provider::mock::MockResponse;
use pled_harness_tools::ToolRegistry;
use pled_harness_tools::builtin::{
    builtin_tools, freehand_tools, orchestrator_tools, subagent_tool_names,
};
use pled_harness_types::{
    Config, Message, ModelProfile, ModelTier, ProfileOverride, PromptVariant, WebConfig,
};

use super::offered;
use super::profile_tests::{every_tier, turn};
use crate::session::Session;
use crate::session::session_tests::setup_test_session_with;

fn freehand_profile(tier: ModelTier) -> ModelProfile {
    ProfileOverride {
        prompt: Some(PromptVariant::Freehand),
        ..Default::default()
    }
    .apply(ModelProfile::builtin(tier))
}

fn names(tools: &ToolRegistry) -> Vec<String> {
    tools.names().map(str::to_string).collect()
}

fn the_orchestrators_tools() -> ToolRegistry {
    orchestrator_tools(&builtin_tools(&WebConfig::default()), false)
}

/// Give the main agent the real built-in set (the test core registers only two stand-ins).
fn with_builtin_tools(session: &Session) {
    let agent = session.main_agent().unwrap();
    *agent.tools.write().unwrap() = the_orchestrators_tools();
}

#[test]
fn the_profile_offers_exactly_bash_and_context() {
    for tier in ModelTier::ALL {
        let tools = offered(the_orchestrators_tools(), &freehand_profile(tier));
        assert_eq!(names(&tools), ["bash", "context"], "{tier:?}");
        let defs = tools.definitions();
        let wire: Vec<&str> = defs.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(wire, ["bash", "context"], "no dispatcher: {tier:?}");
    }
}

#[test]
fn a_subagent_keeps_its_channel_back_and_never_gains_a_tool() {
    let all = builtin_tools(&WebConfig::default());
    let names_of_subagent = subagent_tool_names(&all);
    let subagent = all.subset(
        names_of_subagent
            .iter()
            .map(String::as_str)
            .chain(["report_status", "ask_parent"]),
    );
    let tools = offered(subagent, &freehand_profile(ModelTier::Frontier));
    assert_eq!(
        names(&tools),
        ["ask_parent", "bash", "context", "report_status"]
    );

    // A kind restricted to reading has no `bash`: freehand does not hand it one.
    let reader = all.subset(["read", "grep"]);
    assert!(freehand_tools(&reader).is_empty());
}

#[test]
fn freehand_words_the_two_tools_without_pointing_at_missing_ones() {
    let tools = offered(
        the_orchestrators_tools(),
        &freehand_profile(ModelTier::Frontier),
    );
    let defs = tools.definitions();
    let text = |name: &str| {
        defs.iter()
            .find(|d| d.name == name)
            .map(|d| d.description.clone())
            .unwrap()
    };
    let bash = text("bash");
    for missing in ["`read`", "`grep`", "`glob`", "`bg`", "`edit`"] {
        assert!(!bash.contains(missing), "bash points at {missing}: {bash}");
    }
    let context = text("context");
    assert!(context.contains("never in a step of its own"));
    assert!(!context.contains("pays off"));
    let schema = defs.iter().find(|d| d.name == "context").unwrap();
    assert_eq!(
        schema.input_schema["properties"]["action"]["enum"],
        serde_json::json!(["mark", "compact"])
    );
}

#[test]
fn frontier_defaults_to_freehand_while_other_tiers_keep_their_tools() {
    assert!(
        ModelProfile::builtin(ModelTier::Frontier)
            .prompt
            .is_freehand()
    );
    for tier in [ModelTier::Standard, ModelTier::Flash, ModelTier::Nano] {
        assert!(
            !ModelProfile::builtin(tier).prompt.is_freehand(),
            "{tier:?}"
        );
    }
    let frontier = offered(
        the_orchestrators_tools(),
        &ModelProfile::builtin(ModelTier::Frontier),
    );
    assert_eq!(names(&frontier), ["bash", "context"]);

    let standard = offered(
        the_orchestrators_tools(),
        &ModelProfile::builtin(ModelTier::Standard),
    );
    let defs = standard.definitions();
    let wire: Vec<&str> = defs.iter().map(|d| d.name.as_str()).collect();
    for name in ["read", "edit", "grep", "bash", "context", "plan", "agent"] {
        assert!(wire.contains(&name), "the default standard lost {name}");
    }
}

/// The static prefix of a profile: its system prompt and the tool definitions as sent
/// (the dynamic part is the project's instructions, the same for both). Run with
/// `--nocapture` for the numbers.
fn prefix_chars(profile: &ModelProfile) -> (usize, usize) {
    let tools = offered(the_orchestrators_tools(), profile);
    let schemas: usize = tools
        .definitions()
        .iter()
        .map(|d| serde_json::to_string(d).map_or(0, |s| s.chars().count()))
        .sum();
    let prompt = crate::prompt::system_static(profile.prompt).chars().count();
    (prompt, schemas)
}

#[test]
fn the_freehand_prefix_is_a_fraction_of_the_full_frontier_one() {
    let full_frontier = ModelProfile {
        prompt: PromptVariant::Full,
        ..ModelProfile::builtin(ModelTier::Frontier)
    };
    let (default_prompt, default_tools) = prefix_chars(&full_frontier);
    let (prompt, tools) = prefix_chars(&freehand_profile(ModelTier::Frontier));
    let (default_total, total) = (default_prompt + default_tools, prompt + tools);
    eprintln!(
        "prefix chars: full frontier {default_total} (prompt {default_prompt} + tools \
         {default_tools}, ~{} tokens); freehand {total} (prompt {prompt} + tools {tools}, ~{} tokens)",
        default_total / 4,
        total / 4
    );
    assert!(total * 3 < default_total, "{total} vs {default_total}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_request_carries_the_freehand_prompt_and_two_tools() {
    let (core, mock, _tmp, id) = setup_test_session_with(|config: &mut Config| {
        every_tier(config, |p| {
            p.prompt = Some(PromptVariant::Freehand);
        })
    })
    .await;
    let session = core.session(&id).unwrap();
    with_builtin_tools(&session);
    let mut rx = core.subscribe(&id).unwrap();
    mock.push(MockResponse::Text("ok".into()));
    turn(&session, &mut rx, "hi").await;

    let request = mock.requests().pop().expect("a request");
    assert_eq!(
        request.system_static,
        crate::prompt::system_static(PromptVariant::Freehand)
    );
    let names: Vec<&str> = request.tools.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["bash", "context"]);
    assert!(!request.system_dynamic.contains("## Editing"));
    assert!(!request.system_dynamic.contains("## Skills"));
}

#[tokio::test(flavor = "multi_thread")]
async fn crossing_the_ceiling_does_not_compact_but_an_overflow_does() {
    // A ceiling so low that the mock's 100 prompt tokens always cross it: the default
    // profile compacts here (`the_tier_ceiling_triggers_compaction`), freehand must not.
    let (core, mock, _tmp, id) = setup_test_session_with(|config: &mut Config| {
        every_tier(config, |p| {
            p.prompt = Some(PromptVariant::Freehand);
            p.compact_ceiling = Some(0.002);
        });
        config.context.keep_recent_messages = 2;
        config.context.compaction_threshold = Some(0.002);
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let mut rx = core.subscribe(&id).unwrap();
    for text in ["a", "b", "c"] {
        mock.push(MockResponse::Text("reply".into()));
        turn(&session, &mut rx, text).await;
    }
    assert_eq!(agent.compaction_generation(), 0);
    assert_eq!(mock.requests().len(), 3, "no summary request was sent");

    // The provider refuses the next request for its size: that compacts.
    for i in 0..8 {
        let message = Message::user(format!("old {i} {}", "x".repeat(1500)));
        crate::turn::persist_history_message(&session, &agent, message)
            .await
            .unwrap();
    }
    mock.push(MockResponse::ContextLength(
        "This model's maximum context length is 16384 tokens. However, you requested 20000 tokens."
            .into(),
    ));
    mock.push(MockResponse::Text(
        crate::compaction::compaction_tests::SUMMARY.into(),
    ));
    mock.push(MockResponse::Text("done".into()));
    turn(&session, &mut rx, "current task").await;
    assert_eq!(agent.compaction_generation(), 1);
}
