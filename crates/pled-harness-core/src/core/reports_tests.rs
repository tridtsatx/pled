use std::collections::BTreeMap;
use std::sync::Arc;

use pled_harness_config::Paths;
use pled_harness_exec::{SecretSet, TaskManager};
use pled_harness_mcp::McpPool;
use pled_harness_provider::{MockProvider, ProviderRegistry};
use pled_harness_store::Store;
use pled_harness_tools::ToolRegistry;
use pled_harness_types::{
    AgentId, Attach, BugCategory, CallId, Config, FeedbackCategory, Mode, ModelInfo, ModelKind,
    ModelRoute, Reply, ReportSource, Request, ToolStatus, TranscriptItem, TranscriptKind,
};

use crate::core::network::NetworkMode;
use crate::core::{Core, CoreDeps};

async fn test_core(root: &std::path::Path, network: NetworkMode) -> Arc<Core> {
    let paths = Paths::under(root);
    std::fs::create_dir_all(&paths.state_dir).unwrap();
    let mut cfg = Config::default();
    cfg.provider.default = Some("mock/m".to_owned());
    cfg.telemetry.url = "http://127.0.0.1:1".to_owned();
    let mut reg =
        ProviderRegistry::from_config_with_paths(&cfg, &BTreeMap::new(), None, &paths).unwrap();
    let mock = Arc::new(MockProvider::new("mock"));
    mock.set_models(vec![ModelInfo {
        route: ModelRoute::new("mock", "m"),
        display_name: "M".to_owned(),
        kind: ModelKind::Chat,
        ..Default::default()
    }]);
    reg.insert(mock);
    reg.set_default_route(Some(ModelRoute::new("mock", "m")));
    let core = Core::with_network(
        CoreDeps {
            marketplace: Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
                Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
                paths.cache_dir.join("marketplace"),
                paths.cache_dir.join("plugins"),
                pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
            )),
            config: Arc::new(cfg),
            paths,
            providers: Arc::new(reg),
            tools: ToolRegistry::new(),
            tasks: TaskManager::new(root.join("tasks"), Default::default()),
            mcp: McpPool::new(Default::default(), None, None),
            plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
            store: Store::open_in_memory().unwrap(),
            app_version: "1.2.1+abc1234".into(),
            skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
        },
        network,
    )
    .await;
    core.deps.tasks.redactor().set(SecretSet::new([(
        "custom api key".into(),
        "super_secret_daemon_key_12345".into(),
    )]));
    core
}

async fn open_session_with_secret_content(
    core: &Arc<Core>,
    cwd: &std::path::Path,
) -> pled_harness_types::SessionId {
    let sid = core
        .open_session(Attach::New {
            cwd: cwd.to_path_buf(),
            model: Some(ModelRoute::new("mock", "m")),
            effort: None,
            mode: Some(Mode::Build),
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .unwrap();
    let session = core.session(&sid).unwrap();
    let main = session.main_agent().unwrap();
    {
        let mut t = main.transcript.lock().unwrap();
        t.tail.push_back(TranscriptItem {
            seq: 1,
            agent: AgentId::main(),
            ts_ms: 1,
            kind: TranscriptKind::User {
                text: "This confidential prompt contains private user architecture notes."
                    .to_owned(),
            },
        });
        t.tail.push_back(TranscriptItem {
            seq: 2,
            agent: AgentId::main(),
            ts_ms: 2,
            kind: TranscriptKind::ToolCall {
                call_id: CallId::new("c1"),
                name: "private_server__run_query".to_owned(),
                title: "Query src/secrets/private_keys.rs".to_owned(),
                intent: Some("read secret config".to_owned()),
                status: ToolStatus::Error,
                preview: "super_secret_daemon_key_12345 leaked output".to_owned(),
                diff: None,
                duration_ms: Some(15),
                task: None,
            },
        });
    }
    sid
}

#[tokio::test]
async fn preview_includes_only_allowlisted_diagnostics_and_excludes_session_data() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = tmp.path().join("private-project");
    std::fs::create_dir_all(&ws).unwrap();
    let core = test_core(tmp.path(), NetworkMode::Online).await;
    let sid = open_session_with_secret_content(&core, &ws).await;

    std::fs::write(
        core.deps.paths.daemon_log(),
        format!(
            "2026-12-25T10:00:00.000Z INFO  pled_harness_core: drop info\n\
             2026-12-25T10:00:01.000Z WARN  pled_harness_core: timeout sid={sid} key=super_secret_daemon_key_12345 cwd={}\n",
            ws.display()
        ),
    )
    .unwrap();

    let reply = core
        .handle_global(&Request::PreviewBugReport {
            session: Some(sid.clone()),
            source: ReportSource::SlashCommand,
            category: BugCategory::Tools,
            title: "Tool call failed".into(),
            description: "MCP tool returned an unexpected error status.".into(),
            include_diagnostics: true,
        })
        .await
        .expect("handled");
    let Reply::BugReportPreview(preview) = reply else {
        panic!("expected BugReportPreview, got {reply:?}");
    };
    assert!(preview.privacy.passed, "{:?}", preview.privacy.violation);
    assert!(preview.payload_json.contains("\"mcp\""));
    for forbidden in [
        sid.as_str(),
        &ws.to_string_lossy(),
        "super_secret_daemon_key_12345",
        "private_server__run_query",
        "private_keys.rs",
        "confidential prompt",
        "drop info",
    ] {
        assert!(
            !preview.payload_json.contains(forbidden),
            "leaked {forbidden} in {}",
            preview.payload_json
        );
    }
}

#[tokio::test]
async fn submit_blocks_secrets_cwd_and_session_excerpts_before_network() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = tmp.path().join("private-project");
    std::fs::create_dir_all(&ws).unwrap();
    let core = test_core(tmp.path(), NetworkMode::Online).await;
    let sid = open_session_with_secret_content(&core, &ws).await;

    let cases = [
        (
            "Auth failure",
            "Failed with super_secret_daemon_key_12345 while retrying.",
        ),
        ("Bad session", &format!("Failure happened inside {sid}.")),
        (
            "Copied prompt",
            "This confidential prompt contains private user architecture notes.",
        ),
    ];
    for (title, desc) in cases {
        let reply = core
            .handle_global(&Request::SubmitBugReport {
                session: Some(sid.clone()),
                source: ReportSource::SlashCommand,
                category: BugCategory::General,
                title: title.into(),
                description: desc.into(),
                include_diagnostics: false,
            })
            .await
            .expect("handled");
        match reply {
            Reply::Error { message } => {
                assert!(
                    !message.contains("super_secret_daemon_key_12345"),
                    "error leaked secret: {message}"
                );
                assert!(
                    message.contains("privacy")
                        || message.contains("secret")
                        || message.contains("session")
                        || message.contains("path"),
                    "unexpected error: {message}"
                );
            }
            other => panic!("expected privacy refusal, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn zdr_blocks_agent_reports_and_isolated_blocks_submit_only() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = tmp.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let core = test_core(tmp.path(), NetworkMode::Isolated { relay: None }).await;
    let sid = open_session_with_secret_content(&core, &ws).await;

    // Preview remains allowed offline.
    let preview = core
        .handle_global(&Request::PreviewBugReport {
            session: Some(sid.clone()),
            source: ReportSource::Cli,
            category: BugCategory::Ui,
            title: "Offline preview".into(),
            description: "Checking preview while isolated from network.".into(),
            include_diagnostics: true,
        })
        .await
        .expect("handled");
    assert!(matches!(preview, Reply::BugReportPreview(_)));

    // Submit is blocked in Isolated mode.
    let isolated_submit = core
        .handle_global(&Request::SubmitFeedback {
            session: Some(sid.clone()),
            source: ReportSource::Cli,
            category: FeedbackCategory::Feature,
            message: "Add a filter chip.".into(),
        })
        .await
        .expect("handled");
    assert!(matches!(isolated_submit, Reply::Error { .. }));

    // ZDR blocks agent-originated previews and submissions.
    let online_core = test_core(tmp.path(), NetworkMode::Online).await;
    let zdr_sid = open_session_with_secret_content(&online_core, &ws).await;
    online_core
        .session(&zdr_sid)
        .unwrap()
        .meta
        .write()
        .unwrap()
        .zdr = true;
    let zdr_reply = online_core
        .handle_global(&Request::PreviewBugReport {
            session: Some(zdr_sid),
            source: ReportSource::Agent,
            category: BugCategory::Tools,
            title: "Tool error".into(),
            description: "Testing ZDR refusal for agent reports.".into(),
            include_diagnostics: false,
        })
        .await
        .expect("handled");
    match zdr_reply {
        Reply::Error { message } => assert!(message.starts_with("zdr_blocked"), "{message}"),
        other => panic!("expected zdr_blocked, got {other:?}"),
    }
}
