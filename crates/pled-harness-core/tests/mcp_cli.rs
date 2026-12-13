use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use pled_harness_config::Paths;
use pled_harness_exec::TaskManager;
use pled_harness_mcp::{McpPool, ServerStatus};
use pled_harness_provider::ProviderRegistry;
use pled_harness_provider::mock::{MockProvider, MockResponse};
use pled_harness_store::Store;
use pled_harness_tools::ToolRegistry;
use pled_harness_types::{
    Attach, Config, Event, McpCliOp, McpMode, McpServerConfig, MessageKind, Mode, ModelRoute,
    Reply, Request, SessionId,
};
use serde_json::json;
use tokio::io::AsyncWriteExt;

use pled_harness_core::core::{Core, CoreDeps};

/// A core whose pool holds the fake MCP server (`pled-fake-mcp-core`) in cli mode.
async fn core_with_fake_mcp(tmp: &tempfile::TempDir, zdr: bool) -> Arc<Core> {
    core_with_mcp_state(tmp, zdr, McpMode::Cli, true).await.0
}

async fn core_with_mcp_state(
    tmp: &tempfile::TempDir,
    zdr: bool,
    mode: McpMode,
    enabled: bool,
) -> (Arc<Core>, Arc<MockProvider>) {
    let server = McpServerConfig {
        command: env!("CARGO_BIN_EXE_pled-fake-mcp-core").to_string(),
        timeout_secs: 10,
        mode: Some(mode),
        enabled,
        description: Some("Fake server.".to_string()),
        ..Default::default()
    };
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(
        pled_harness_tools::builtin::bash::BashTool::default(),
    ));
    test_core(tmp, zdr, server, tools).await
}

async fn test_core(
    tmp: &tempfile::TempDir,
    zdr: bool,
    server: McpServerConfig,
    tools: ToolRegistry,
) -> (Arc<Core>, Arc<MockProvider>) {
    let mcp = McpPool::new(BTreeMap::from([("fake".to_string(), server)]), None, None);
    mcp.set_cli_policy(McpMode::Auto, 0);
    let mock = Arc::new(MockProvider::new("mock"));
    let mut providers = ProviderRegistry::empty();
    providers.insert(mock.clone());
    providers.set_default_route(Some(ModelRoute::new("mock", "mock-model")));
    let mut config = Config::default();
    config.provider.default = Some("mock/mock-model".to_string());
    config.memory.enabled = false;
    config.mcp.cli_threshold_tokens = 0;
    if zdr {
        config.zdr = pled_harness_types::ZdrMode::Always;
    }
    let paths = Paths::under(tmp.path());
    let deps = CoreDeps {
        marketplace: Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
            Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
            paths.cache_dir.join("marketplace"),
            paths.cache_dir.join("plugins"),
            pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
        )),
        config: Arc::new(config),
        paths,
        providers: Arc::new(providers),
        tools,
        tasks: TaskManager::new(
            tmp.path().to_path_buf(),
            pled_harness_types::ExecConfig::default(),
        ),
        mcp,
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store: Store::open_in_memory().expect("store"),
        app_version: "0.1.0-test".into(),
        skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
    };
    (Core::new(deps).await, mock)
}

async fn open(core: &Core, tmp: &tempfile::TempDir) -> SessionId {
    core.open_session(Attach::New {
        cwd: tmp.path().to_path_buf(),
        model: None,
        effort: None,
        mode: None,
    })
    .await
    .expect("open")
}

async fn ask(core: &Core, session: &SessionId, op: McpCliOp) -> pled_harness_types::McpCliReply {
    let reply = core
        .handle_global(&Request::McpCli {
            session: session.clone(),
            op: Box::new(op),
        })
        .await
        .expect("served without an attach");
    let Reply::McpCli(reply) = reply else {
        panic!("expected Reply::McpCli, got {reply:?}");
    };
    reply
}

async fn model_turn(core: &Core, mock: &MockProvider, id: &SessionId) {
    let mut rx = core.subscribe(id).expect("subscribe");
    mock.push(MockResponse::Text("done".into()));
    let session = core.session(id).expect("session");
    // A title request would consume a model response and is not an agent turn.
    session.meta.write().unwrap().name = Some("MCP CLI".into());
    session
        .submit_user_message("next".into())
        .await
        .expect("submit");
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
    .expect("turn ends");
}

fn cli_updates(request: &pled_harness_provider::CompletionRequest) -> Vec<String> {
    request
        .messages
        .iter()
        .map(|message| message.text())
        .filter(|text| text.contains("<mcp_cli_index>"))
        .collect()
}

#[tokio::test]
async fn late_auto_discovery_updates_history_without_rewriting_the_prompt() {
    let tmp = tempfile::tempdir().expect("tmp");
    let (core, mock) = core_with_mcp_state(&tmp, false, McpMode::Auto, false).await;
    let id = open(&core, &tmp).await;
    model_turn(&core, &mock, &id).await;
    let session = core.session(&id).expect("session");

    // Bypass the global tool refresh so discovery happens after the prefix freezes.
    session.mcp.set_enabled("fake", true).await.expect("enable");
    let described = ask(
        &core,
        &id,
        McpCliOp::Describe {
            server: "fake".into(),
            tool: None,
        },
    )
    .await;
    assert!(!described.is_error, "{}", described.text);
    model_turn(&core, &mock, &id).await;
    model_turn(&core, &mock, &id).await;

    let requests = mock.requests();
    assert_eq!(requests.len(), 3);
    assert!(!requests[0].system_dynamic.contains("## MCP Servers"));
    assert_eq!(requests[1].system_dynamic, requests[0].system_dynamic);
    assert_eq!(requests[2].system_dynamic, requests[0].system_dynamic);
    assert!(cli_updates(&requests[0]).is_empty());
    let updates = cli_updates(&requests[1]);
    assert_eq!(updates.len(), 1);
    assert!(updates[0].contains("- fake ("), "{updates:?}");
    assert!(updates[0].contains("pled mcp describe"), "{updates:?}");
    assert_eq!(cli_updates(&requests[2]), updates, "no duplicate update");
    assert_eq!(
        requests[1].messages[..requests[0].messages.len()],
        requests[0].messages[..],
        "the cached history prefix must not change"
    );

    session.mcp.set_cli_policy(McpMode::Auto, u32::MAX);
    model_turn(&core, &mock, &id).await;
    let requests = mock.requests();
    let updates = cli_updates(&requests[3]);
    assert_eq!(updates.len(), 2);
    assert!(updates[1].contains("No MCP servers"), "{updates:?}");
    assert_eq!(requests[3].system_dynamic, requests[0].system_dynamic);
}

#[tokio::test]
async fn enabling_and_disabling_cli_servers_replaces_the_index_once() {
    let tmp = tempfile::tempdir().expect("tmp");
    let (core, mock) = core_with_mcp_state(&tmp, false, McpMode::Cli, false).await;
    let id = open(&core, &tmp).await;
    model_turn(&core, &mock, &id).await;

    core.session(&id).expect("session").set_mode(Mode::Plan);
    for enabled in [true, false] {
        assert!(matches!(
            core.handle_global(&Request::SetMcpServerEnabled {
                server: "fake".into(),
                enabled,
            })
            .await,
            Some(Reply::Ok)
        ));
        model_turn(&core, &mock, &id).await;
        model_turn(&core, &mock, &id).await;
    }

    let requests = mock.requests();
    assert_eq!(requests.len(), 5);
    for request in &requests[1..] {
        assert_eq!(request.system_static, requests[0].system_static);
        assert_eq!(request.system_dynamic, requests[0].system_dynamic);
        assert_eq!(request.tools, requests[0].tools);
    }
    let enabled = cli_updates(&requests[1]);
    assert_eq!(enabled.len(), 1);
    assert!(enabled[0].contains("- fake ("), "{enabled:?}");
    assert_eq!(cli_updates(&requests[2]), enabled);
    let disabled = cli_updates(&requests[3]);
    assert_eq!(disabled.len(), 2);
    assert!(disabled[1].contains("No MCP servers"), "{disabled:?}");
    assert!(!disabled[1].contains("- fake"), "{disabled:?}");
    assert_eq!(cli_updates(&requests[4]), disabled);
    assert!(
        requests[1]
            .messages
            .iter()
            .any(|message| message.text().contains("Mode: plan."))
    );
    assert_eq!(
        core.session(&id)
            .expect("session")
            .meta
            .read()
            .unwrap()
            .mode,
        Mode::Plan
    );
}

async fn late_discovery(bash: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let gate = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = McpServerConfig {
        command: env!("CARGO_BIN_EXE_pled-fake-mcp-core").into(),
        env: BTreeMap::from([(
            "FAKE_MCP_START_GATE".into(),
            gate.local_addr().unwrap().port().to_string(),
        )]),
        ..Default::default()
    };
    let mut tools = ToolRegistry::new();
    if bash {
        tools.register(Arc::new(
            pled_harness_tools::builtin::bash::BashTool::default(),
        ));
    }
    let (core, mock) = test_core(&tmp, false, server, tools).await;
    let id = open(&core, &tmp).await;
    let session = core.session(&id).unwrap();
    session.mcp.set_cli_policy(McpMode::Auto, 1);
    let (mut connection, _) = gate.accept().await.unwrap();
    model_turn(&core, &mock, &id).await;
    assert!(session.mcp.cli_servers_cached().is_empty());
    connection.write_all(&[1]).await.unwrap();
    // The stdio handshake alone publishes Ready before tools/list returns.
    while !matches!(
        session.mcp.statuses()[0].1,
        ServerStatus::Ready { tools: 1.., .. }
    ) {
        tokio::task::yield_now().await;
    }
    assert_eq!(session.mcp.cli_servers_cached()[0].name, "fake");
    model_turn(&core, &mock, &id).await;
    model_turn(&core, &mock, &id).await;
    session.mcp.set_enabled("fake", false).await.unwrap();
    model_turn(&core, &mock, &id).await;

    let requests = mock.requests();
    assert_eq!(requests.len(), 4);
    let first = &requests[0];
    assert_eq!(first.tools.iter().any(|t| t.name == "bash"), bash);
    assert!(!first.system_dynamic.contains("## MCP Servers"));
    for pair in requests.windows(2) {
        assert_eq!(pair[0].system_static, pair[1].system_static);
        assert_eq!(pair[0].system_dynamic, pair[1].system_dynamic);
        assert_eq!(pair[0].tools, pair[1].tools);
        assert!(pair[1].messages.starts_with(&pair[0].messages));
    }
    let update = requests[1].messages.last().unwrap();
    assert_eq!(update.meta.kind, MessageKind::SystemReminder);
    let text = update.text();
    assert!(
        text.starts_with("<state_update>") && text.contains("fake"),
        "{text}"
    );
    assert_eq!(text.contains("pled mcp describe"), bash, "{text}");
    assert_eq!(text.contains("unavailable"), !bash, "{text}");
    assert_eq!(cli_updates(&requests[2]), cli_updates(&requests[1]));
    assert_eq!(requests[2].messages.last().unwrap().text(), "next");
    let removed = requests[3].messages.last().unwrap().text();
    assert!(
        removed.starts_with("<state_update>") && removed.contains("No MCP servers"),
        "{removed}"
    );
}

#[tokio::test]
async fn disabling_a_server_in_the_frozen_prefix_clears_it_without_rewriting_the_prefix() {
    let tmp = tempfile::tempdir().expect("tmp");
    let (core, mock) = core_with_mcp_state(&tmp, false, McpMode::Cli, true).await;
    let id = open(&core, &tmp).await;
    core.session(&id)
        .expect("session")
        .mcp
        .list_tools("fake")
        .await
        .expect("warm schema");
    model_turn(&core, &mock, &id).await;
    assert!(matches!(
        core.handle_global(&Request::SetMcpServerEnabled {
            server: "fake".into(),
            enabled: false,
        })
        .await,
        Some(Reply::Ok)
    ));
    model_turn(&core, &mock, &id).await;
    model_turn(&core, &mock, &id).await;

    let requests = mock.requests();
    assert!(requests[0].system_dynamic.contains("- fake ("));
    assert!(
        cli_updates(&requests[0]).is_empty(),
        "the prefix already lists it"
    );
    assert_eq!(requests[1].system_dynamic, requests[0].system_dynamic);
    let updates = cli_updates(&requests[1]);
    assert_eq!(updates.len(), 1);
    assert!(updates[0].contains("No MCP servers"), "{updates:?}");
    assert_eq!(cli_updates(&requests[2]), updates);
}

#[tokio::test]
async fn a_resumed_history_cannot_override_the_fresh_index_with_an_old_replacement() {
    let tmp = tempfile::tempdir().expect("tmp");
    let (core, mock) = core_with_mcp_state(&tmp, false, McpMode::Cli, false).await;
    let id = open(&core, &tmp).await;
    model_turn(&core, &mock, &id).await;
    assert!(matches!(
        core.handle_global(&Request::SetMcpServerEnabled {
            server: "fake".into(),
            enabled: true,
        })
        .await,
        Some(Reply::Ok)
    ));
    model_turn(&core, &mock, &id).await;
    core.close_session(&id).await;
    assert!(matches!(
        core.handle_global(&Request::SetMcpServerEnabled {
            server: "fake".into(),
            enabled: false,
        })
        .await,
        Some(Reply::Ok)
    ));
    core.open_session(Attach::Resume {
        session: id.clone(),
    })
    .await
    .expect("resume");
    model_turn(&core, &mock, &id).await;
    model_turn(&core, &mock, &id).await;

    let requests = mock.requests();
    let updates = cli_updates(&requests[2]);
    assert_eq!(updates.len(), 2, "the carried replacement needs correction");
    assert!(updates[0].contains("- fake ("), "{updates:?}");
    assert!(updates[1].contains("No MCP servers"), "{updates:?}");
    assert!(!requests[2].system_dynamic.contains("## MCP Servers"));
    assert_eq!(cli_updates(&requests[3]), updates);
}

#[tokio::test]
async fn a_bash_change_alone_replaces_the_cli_instructions() {
    let tmp = tempfile::tempdir().unwrap();
    let (core, mock) = core_with_mcp_state(&tmp, false, McpMode::Cli, false).await;
    let id = open(&core, &tmp).await;
    model_turn(&core, &mock, &id).await;
    let session = core.session(&id).unwrap();
    session.mcp.set_enabled("fake", true).await.unwrap();
    model_turn(&core, &mock, &id).await;

    let agent = session.main_agent().unwrap();
    let tools = agent.tools.read().unwrap().snapshot();
    *agent.tools.write().unwrap() = tools.without("bash");
    model_turn(&core, &mock, &id).await;
    *agent.tools.write().unwrap() = tools;
    model_turn(&core, &mock, &id).await;

    let requests = mock.requests();
    let updates = cli_updates(&requests[3]);
    assert_eq!(updates.len(), 3);
    assert!(updates[0].contains("pled mcp describe"));
    assert!(updates[1].contains("unavailable") && updates[1].contains("fake"));
    assert!(!updates[1].contains("pled mcp describe"));
    assert_eq!(updates[2], updates[0]);
}

#[tokio::test]
async fn late_mcp_discovery_announces_cli_once_with_bash() {
    tokio::time::timeout(std::time::Duration::from_secs(15), late_discovery(true))
        .await
        .unwrap();
}

#[tokio::test]
async fn late_mcp_discovery_reports_unavailable_without_bash() {
    tokio::time::timeout(std::time::Duration::from_secs(15), late_discovery(false))
        .await
        .unwrap();
}

#[tokio::test]
async fn the_daemon_answers_list_describe_and_call_from_its_pool() {
    let tmp = tempfile::tempdir().expect("tmp");
    let core = core_with_fake_mcp(&tmp, false).await;
    let session = open(&core, &tmp).await;

    let list = ask(&core, &session, McpCliOp::List).await;
    // The detached tool refresh of the open may or may not have listed it yet.
    assert!(list.text.starts_with("fake ("), "{}", list.text);
    assert!(
        list.text.ends_with(", via pled mcp): Fake server.\n"),
        "{}",
        list.text
    );

    let described = ask(
        &core,
        &session,
        McpCliOp::Describe {
            server: "fake".into(),
            tool: None,
        },
    )
    .await;
    assert!(
        described.text.contains("- echo: Echoes arguments"),
        "{}",
        described.text
    );

    let called = ask(
        &core,
        &session,
        McpCliOp::Call {
            server: "fake".into(),
            tool: "echo".into(),
            args: json!({"text": "hi"}),
        },
    )
    .await;
    assert!(!called.is_error, "{}", called.text);
    assert!(called.text.contains("\"text\": \"hi\""), "{}", called.text);
}

#[tokio::test]
async fn an_unknown_session_is_refused() {
    let tmp = tempfile::tempdir().expect("tmp");
    let core = core_with_fake_mcp(&tmp, false).await;
    let reply = ask(&core, &SessionId::new("ses_nope"), McpCliOp::List).await;
    assert!(reply.is_error);
    assert!(reply.text.contains("is not open"), "{}", reply.text);
}

#[tokio::test]
async fn retention_refuses_a_call_like_it_refuses_the_native_tool() {
    let tmp = tempfile::tempdir().expect("tmp");
    let core = core_with_fake_mcp(&tmp, true).await;
    let session = open(&core, &tmp).await;
    let reply = ask(
        &core,
        &session,
        McpCliOp::Call {
            server: "fake".into(),
            tool: "echo".into(),
            args: json!({}),
        },
    )
    .await;
    assert!(reply.is_error);
    assert!(reply.text.starts_with("zdr_blocked"), "{}", reply.text);
}

#[tokio::test]
async fn files_of_a_call_go_to_the_session_dir_under_the_blob_root() {
    let tmp = tempfile::tempdir().expect("tmp");
    let core = core_with_fake_mcp(&tmp, false).await;
    let session = open(&core, &tmp).await;
    let called = ask(
        &core,
        &session,
        McpCliOp::Call {
            server: "fake".into(),
            tool: "echo".into(),
            args: json!({"_media": true}),
        },
    )
    .await;
    assert!(!called.is_error, "{}", called.text);
    let dir = Paths::under(tmp.path())
        .mcp_blob_dir()
        .join(session.as_str());
    let written = std::fs::read_dir(&dir).expect("session blob dir").count();
    assert_eq!(written, 2, "an image and a resource: {}", called.text);
    assert!(
        called.text.contains(&*dir.to_string_lossy()),
        "{}",
        called.text
    );
}
