use std::sync::Arc;

use pled_harness_config::Paths;
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_provider::ProviderRegistry;
use pled_harness_provider::effort_updates::EffortUpdateWire;
use pled_harness_provider::mock::{MockProvider, MockResponse};
use pled_harness_store::Store;
use pled_harness_tools::{ToolCtx, ToolRegistry};
use pled_harness_types::{
    AgentId, Attach, AutoEffortMode, CallId, Config, Effort, EffortUpdate, Message, Mode,
    ModelRoute,
};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::{parse_decider_effort, prepare_step_effort};
use crate::core::{Core, CoreDeps};
use crate::session::Session;

async fn test_session(
    provider: Arc<MockProvider>,
    model: &str,
) -> (
    Arc<Core>,
    Arc<Session>,
    Arc<crate::agent::Agent>,
    tempfile::TempDir,
) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let store = Store::open_in_memory().expect("store");
    let mut cfg = Config::default();
    cfg.provider.default = Some(format!("mock/{model}"));
    cfg.providers.insert("mock".to_owned(), Default::default());

    let mut providers = ProviderRegistry::empty();
    providers.insert(provider);
    providers.set_default_route(Some(ModelRoute::new("mock", model)));

    let tasks = TaskManager::new(tmp.path().to_path_buf(), cfg.exec.clone());
    let mcp = McpPool::new(Default::default(), None, None);
    let paths = Paths::under(tmp.path());
    let tools = pled_harness_tools::builtin_tools(&cfg.web);
    let deps = CoreDeps {
        marketplace: Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
            Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
            paths.cache_dir.join("marketplace"),
            paths.cache_dir.join("plugins"),
            pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
        )),
        config: Arc::new(cfg),
        paths,
        providers: Arc::new(providers),
        tools,
        tasks,
        mcp,
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store,
        app_version: "0.1.0-test".into(),
        skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
    };
    let core = Core::new(deps).await;
    let session_id = core
        .open_session(Attach::New {
            cwd: tmp.path().to_path_buf(),
            model: Some(ModelRoute::new("mock", model)),
            effort: Some(Effort::Low),
            mode: Some(Mode::Build),
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .expect("open session");
    let session = core.session(&session_id).expect("session");
    let main = session.main_agent().expect("main agent");
    (core, session, main, tmp)
}

#[test]
fn parse_decider_effort_accepts_json_fenced_and_bare_words() {
    assert_eq!(
        parse_decider_effort(r#"{"effort":"high"}"#),
        Some(Effort::High)
    );
    assert_eq!(
        parse_decider_effort("```json\n{\"effort\":\"xhigh\"}\n```"),
        Some(Effort::XHigh)
    );
    assert_eq!(parse_decider_effort("low"), Some(Effort::Low));
    assert_eq!(parse_decider_effort("unknown"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn manual_effort_change_stamps_effort_before_and_coalesces_on_unsent_turn() {
    let mock = Arc::new(MockProvider::new("mock").with_effort_updates(true));
    let (_core, session, main, _tmp) = test_session(mock.clone(), "claude-opus-5").await;
    let provider: Arc<dyn pled_harness_provider::Provider> = mock.clone();
    let route = ModelRoute::new("mock", "claude-opus-5");
    let cancel = CancellationToken::new();

    // Turn 1: Low
    let (seq1, m1) = main.history.lock().unwrap().push(Message::user("first"));
    session
        .store
        .append_message_arc(&session.id, &AgentId::main(), seq1, m1)
        .await
        .expect("append");
    let (top1, committed1) =
        prepare_step_effort(&session, &main, &cancel, &provider, &route, true).await;
    assert_eq!(top1, Effort::Low);
    let _ = main.history.lock().unwrap().for_request();
    main.set_last_sent_effort(committed1);
    let (_, a1) = main
        .history
        .lock()
        .unwrap()
        .push(Message::assistant_text("ok"));
    let _ = a1;

    // Turn 2: change Low -> High -> Low -> Max before sending U2; should coalesce back to None, then Low -> Max.
    let (seq2, m2) = main.history.lock().unwrap().push(Message::user("second"));
    session
        .store
        .append_message_arc(&session.id, &AgentId::main(), seq2, m2)
        .await
        .expect("append");
    session.set_effort(Effort::High).await;
    let (_, _) = prepare_step_effort(&session, &main, &cancel, &provider, &route, true).await;
    assert_eq!(
        main.history.lock().unwrap().messages[2].meta.effort_before,
        Some(EffortUpdate {
            from: Effort::Low,
            to: Effort::High
        })
    );
    // Still unsent (wire_len == 1), simulate change back to Low then reload check.
    session.set_effort(Effort::Low).await;
    let (top2, _) = prepare_step_effort(&session, &main, &cancel, &provider, &route, true).await;
    assert_eq!(top2, Effort::Low);
    assert_eq!(
        main.history.lock().unwrap().messages[2].meta.effort_before,
        None
    );

    // Change to Max and verify persisted in SQLite.
    session.set_effort(Effort::Max).await;
    let (top3, _) = prepare_step_effort(&session, &main, &cancel, &provider, &route, true).await;
    assert_eq!(top3, Effort::Low);
    let rows = session
        .store
        .load_messages(&session.id, &AgentId::main())
        .await
        .expect("load");
    assert_eq!(
        rows[1].message.meta.effort_before,
        Some(EffortUpdate {
            from: Effort::Low,
            to: Effort::Max
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn decider_mode_calls_model_and_stamps_effort_before_turn_two() {
    let mock = Arc::new(MockProvider::new("mock").with_effort_updates(true));
    mock.push(MockResponse::Text(r#"{"effort":"high"}"#.to_owned()));
    let (_core, session, main, _tmp) = test_session(mock.clone(), "claude-opus-5").await;
    let provider: Arc<dyn pled_harness_provider::Provider> = mock.clone();
    let route = ModelRoute::new("mock", "claude-opus-5");
    let cancel = CancellationToken::new();

    session
        .set_auto_effort(AutoEffortMode::Decider)
        .await
        .expect("enable decider");

    // Turn 1 sent at Low.
    main.history.lock().unwrap().push(Message::user("hi"));
    main.set_last_sent_effort(Effort::Low);
    let _ = main.history.lock().unwrap().for_request();
    main.history
        .lock()
        .unwrap()
        .push(Message::assistant_text("hello"));

    // Turn 2 triggers decider -> High, stamped on U2 with top-level pinned to Low.
    main.history
        .lock()
        .unwrap()
        .push(Message::user("fix the subtle deadlock in turn loop"));
    let (top, _committed) =
        prepare_step_effort(&session, &main, &cancel, &provider, &route, true).await;
    assert_eq!(top, Effort::Low);
    assert_eq!(session.meta().effort, Effort::High);
    assert_eq!(
        main.history.lock().unwrap().messages[2].meta.effort_before,
        Some(EffortUpdate {
            from: Effort::Low,
            to: Effort::High
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn unsupported_model_rejects_auto_effort_and_hides_set_effort_tool() {
    let mock = Arc::new(MockProvider::new("mock").with_effort_updates(false));
    let (_core, session, main, _tmp) = test_session(mock, "deepseek-v4-pro").await;

    assert!(
        session
            .set_auto_effort(AutoEffortMode::Decider)
            .await
            .is_err()
    );
    assert!(
        session
            .set_auto_effort(AutoEffortMode::SelfTool)
            .await
            .is_err()
    );
    let offered = session.offered_tools(&main);
    assert!(
        offered
            .get(pled_harness_tools::builtin::set_effort::NAME)
            .is_none()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn self_tool_mode_exposes_tool_and_handles_responses_vs_anthropic_timing() {
    let mock = Arc::new(MockProvider::new("mock"));
    mock.set_effort_update_wire(Some(EffortUpdateWire::OpenAiResponsesConfigUpdate));
    let (_core, session, main, _tmp) = test_session(mock.clone(), "gpt-6-sol").await;
    session
        .set_auto_effort(AutoEffortMode::SelfTool)
        .await
        .expect("enable self tool");

    let offered = session.offered_tools(&main);
    let tool = offered
        .get(pled_harness_tools::builtin::set_effort::NAME)
        .expect("set_effort visible in SelfTool mode");

    let provider: Arc<dyn pled_harness_provider::Provider> = mock.clone();
    let route = ModelRoute::new("mock", "gpt-6-sol");
    let cancel = CancellationToken::new();

    main.history.lock().unwrap().push(Message::user("start"));
    let (_top1, committed1) =
        prepare_step_effort(&session, &main, &cancel, &provider, &route, true).await;
    let _ = main.history.lock().unwrap().for_request();
    main.set_last_sent_effort(committed1);
    main.history
        .lock()
        .unwrap()
        .push(Message::tool_result("c1".into(), "ok", false));

    let host = Arc::new(crate::host::SessionHost {
        session: session.clone(),
        agent: AgentId::main(),
    });
    let ctx = ToolCtx {
        session: session.id.clone(),
        agent: AgentId::main(),
        agent_name: "main".to_owned(),
        call_id: CallId::new("c1"),
        cwd: session.meta().cwd.clone(),
        mode: Mode::Build,
        host,
        cancel: CancellationToken::new(),
        output_cap_chars: 16_000,
        exec_yield_after: std::time::Duration::from_secs(5),
        exec_default_timeout: std::time::Duration::from_secs(30),
        tool_name: None,
        tool_kind: None,
        tools: ToolRegistry::new(),
    };
    let out = tool
        .call(json!({ "effort": "high", "reason": "complex bug" }), &ctx)
        .await
        .expect("tool call");
    assert!(out.content.contains("next step"), "{}", out.content);
    assert_eq!(session.meta().effort, Effort::High);

    // On OpenAI Responses, mid-tool-loop step stamps immediately on the unsent tool result.
    let (top, _committed) =
        prepare_step_effort(&session, &main, &cancel, &provider, &route, false).await;
    assert_eq!(top, Effort::Low);
    assert_eq!(
        main.history.lock().unwrap().messages[1].meta.effort_before,
        Some(EffortUpdate {
            from: Effort::Low,
            to: Effort::High
        })
    );

    // Clear and model switch reset effort tracking and clear stale markers.
    main.history.lock().unwrap().clear_effort_markers();
    assert!(
        main.history
            .lock()
            .unwrap()
            .messages
            .iter()
            .all(|m| m.meta.effort_before.is_none())
    );
    main.clear_effort_tracking();
    assert!(main.last_sent_effort().is_none());
}
