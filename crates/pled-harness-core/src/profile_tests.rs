//! The effective profile of a route and what the core applies from it: the static prompt
//! variant and the offered tools (pinned per agent and route), the effort nobody chose,
//! and the compaction ceiling.

use std::sync::Arc;
use std::time::Duration;

use pled_harness_provider::mock::MockResponse;
use pled_harness_types::{
    Config, EditFormat, EditKind, Effort, Event, ModelRoute, ModelTier, ProfileOverride,
    PromptVariant,
};

use crate::session::Session;
use crate::session::session_tests::setup_test_session_with;

pub(super) type Events = tokio::sync::broadcast::Receiver<(u64, Event)>;

pub(super) async fn turn(session: &Arc<Session>, rx: &mut Events, text: &str) {
    session.submit_user_message(text.into()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Ok((_, Event::TurnEnded { agent, .. })) = rx.recv().await
                && agent.is_main()
            {
                return;
            }
        }
    })
    .await
    .expect("the turn ends");
}

/// The test core registers no file tools: give the main agent the three an edit format
/// chooses among.
fn with_file_tools(session: &Session) {
    use pled_harness_tools::builtin::{
        edit::EditTool, memory::MemoryTool, multi_edit::MultiEditTool, write::WriteTool,
    };
    let agent = session.main_agent().unwrap();
    let tools = agent.tools.read().unwrap().clone();
    *agent.tools.write().unwrap() = tools
        .with(Arc::new(EditTool))
        .with(Arc::new(MultiEditTool))
        .with(Arc::new(MemoryTool::default()))
        .with(Arc::new(WriteTool));
}

fn mock_route() -> ModelRoute {
    ModelRoute::new("mock", "mock-model")
}

/// The same override on every tier: the tests hold whatever tier the mock is rated into.
pub(super) fn every_tier(config: &mut Config, set: impl Fn(&mut ProfileOverride)) {
    for tier in ModelTier::ALL {
        set(config.profiles.tier_mut(tier));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_route_runs_on_its_tiers_configured_profile() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|config: &mut Config| {
        for (tier, ceiling) in ModelTier::ALL.into_iter().zip([0.9, 0.8, 0.5, 0.3]) {
            config.profiles.tier_mut(tier).compact_ceiling = Some(ceiling);
        }
    })
    .await;
    let session = core.session(&id).unwrap();
    let tier = session
        .providers
        .model_tier(&mock_route())
        .unwrap_or(ModelTier::Standard);
    let profile = session.model_profile(&mock_route());
    assert_eq!(profile, session.config.model_profile(tier));
    assert_eq!(
        profile.compact_ceiling,
        session.config.profiles.tier(tier).compact_ceiling.unwrap()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_explicit_global_threshold_wins_over_the_tier_ceiling() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|config: &mut Config| {
        every_tier(config, |p| p.compact_ceiling = Some(0.5));
        config.context.compaction_threshold = Some(0.9);
    })
    .await;
    let session = core.session(&id).unwrap();
    assert_eq!(session.model_profile(&mock_route()).compact_ceiling, 0.9);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_request_carries_the_profiles_prompt_and_tool_set() {
    let (core, mock, _tmp, id) = setup_test_session_with(|config: &mut Config| {
        every_tier(config, |p| {
            p.prompt = Some(PromptVariant::Minimal);
            p.edit = Some(EditKind::WholeFile);
        });
    })
    .await;
    let session = core.session(&id).unwrap();
    with_file_tools(&session);
    let mut rx = core.subscribe(&id).unwrap();
    mock.push(MockResponse::Text("ok".into()));
    turn(&session, &mut rx, "hi").await;

    let request = mock.requests().pop().expect("a request");
    assert_eq!(
        request.system_static,
        crate::prompt::system_static(PromptVariant::Minimal)
    );
    let names: Vec<&str> = request.tools.iter().map(|t| t.name.as_str()).collect();
    assert!(!names.contains(&"edit"), "{names:?}");
    assert!(!names.contains(&"multi_edit"), "{names:?}");
    assert!(names.contains(&"write"), "{names:?}");
    assert!(request.system_dynamic.contains("## Editing"));
    assert!(
        request
            .system_dynamic
            .contains("partial edits are not available")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn exact_edits_keep_the_edit_tools_and_the_full_prompt() {
    let (core, mock, _tmp, id) = setup_test_session_with(|config: &mut Config| {
        every_tier(config, |p| {
            p.prompt = Some(PromptVariant::Full);
            p.edit = Some(EditKind::StrReplace);
        });
    })
    .await;
    let session = core.session(&id).unwrap();
    with_file_tools(&session);
    let mut rx = core.subscribe(&id).unwrap();
    mock.push(MockResponse::Text("ok".into()));
    turn(&session, &mut rx, "hi").await;

    let request = mock.requests().pop().expect("a request");
    assert_eq!(
        request.system_static,
        crate::prompt::system_static(PromptVariant::Full)
    );
    let names: Vec<&str> = request.tools.iter().map(|t| t.name.as_str()).collect();
    assert!(names.contains(&"edit"), "{names:?}");
    // `memory` is one line of the lazy-tool dispatcher; `multi_edit` is registered (an
    // old session may call it) but offered nowhere, not even as a line.
    let dispatcher = request
        .tools
        .iter()
        .find(|t| t.name == pled_harness_tools::builtin::lazy::NAME)
        .expect("the dispatcher");
    assert!(dispatcher.description.contains("\n- memory("), "{names:?}");
    assert!(!names.contains(&"multi_edit"), "{names:?}");
    assert!(!dispatcher.description.contains("multi_edit"));
    let agent = session.main_agent().unwrap();
    assert!(session.offered_tools(&agent).get("multi_edit").is_some());
    assert!(!request.system_dynamic.contains("## Editing"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_pin_holds_for_the_route_and_moves_with_it() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_: &mut Config| {}).await;
    let session = core.session(&id).unwrap();
    with_file_tools(&session);
    let agent = session.main_agent().unwrap();
    let first = session.profile_pin(&agent);
    assert_eq!(first.route, mock_route());

    // A pin outlives what the profile says now: the prefix stays as it was sent.
    {
        let mut slot = agent.profile_pin.lock().unwrap();
        slot.as_mut().unwrap().edit = EditFormat::WholeFile;
    }
    assert_eq!(session.profile_pin(&agent).edit, EditFormat::WholeFile);
    assert!(session.offered_tools(&agent).get("edit").is_none());

    // Another route resolves it again.
    let other = ModelRoute::new("mock", "other-model");
    agent.info.write().unwrap().model = other.clone();
    let moved = session.profile_pin(&agent);
    assert_eq!(moved.route, other);
    assert_eq!(moved.edit, session.model_profile(&other).edit);
    assert_eq!(
        session.offered_tools(&agent).get("edit").is_some(),
        moved.edit != EditFormat::WholeFile
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_nobody_chose_an_effort_for_takes_the_tiers_default() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|config: &mut Config| {
        every_tier(config, |p| p.default_effort = Some(Effort::Low));
    })
    .await;
    let session = core.session(&id).unwrap();
    assert_eq!(session.main_agent().unwrap().info().effort, Effort::Low);

    let (core, _mock, _tmp, id) = setup_test_session_with(|config: &mut Config| {
        every_tier(config, |p| p.default_effort = Some(Effort::Low));
        config.provider.effort = Some(Effort::High);
    })
    .await;
    let session = core.session(&id).unwrap();
    assert_eq!(session.main_agent().unwrap().info().effort, Effort::High);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tier_ceiling_triggers_compaction() {
    let (core, mock, _tmp, id) = setup_test_session_with(|config: &mut Config| {
        // 0.085 of the mock's 32K window: above the system prompt and tools, so a fold can
        // get under it (a ceiling below them can only be given up on, never paid for).
        every_tier(config, |p| p.compact_ceiling = Some(0.085));
        config.context.keep_recent_messages = 3;
    })
    .await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let mut rx = core.subscribe(&id).unwrap();
    let usage = |input_tokens| pled_harness_types::Usage {
        input_tokens,
        output_tokens: 20,
        ..Default::default()
    };
    // The folded span must exceed the smallest valid summary to be worth paying for.
    mock.set_usage(usage(1_000));
    mock.push(MockResponse::Text("one ".repeat(800)));
    turn(&session, &mut rx, "a").await;
    mock.set_usage(usage(3_000));
    mock.push(MockResponse::Text(
        crate::compaction::compaction_tests::SUMMARY.into(),
    ));
    mock.push(MockResponse::Text("two".into()));
    mock.push(MockResponse::Text(
        crate::compaction::compaction_tests::SUMMARY.into(),
    ));
    turn(&session, &mut rx, &"b ".repeat(800)).await;
    assert!(agent.compaction_generation() >= 1);
}

#[test]
fn aggressive_pruning_lowers_the_turns_kept_unshaken() {
    use pled_harness_types::PruningMode;
    let keep = crate::compaction::keep_recent_turns;
    assert_eq!(keep(6, PruningMode::AggressiveRules { keep_turns: 3 }), 3);
    assert_eq!(keep(2, PruningMode::AggressiveRules { keep_turns: 3 }), 2);
    assert_eq!(keep(6, PruningMode::Rules), 6);
    assert_eq!(keep(6, PruningMode::ModelMarks), 6);
}
