use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pled_harness_auth::store::{Account, AuthStore};
use pled_harness_config::Paths;
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_provider::ProviderRegistry;
use pled_harness_store::Store;
use pled_harness_tools::ToolRegistry;
use pled_harness_types::protocol::{AuthState, Event, LoginStage, Reply};
use pled_harness_types::{Attach, Config, ProviderConfig, ProviderDefaults, ProviderKind};

use crate::auth::{
    AuthDriver, LoginOutcome, Progress, ProgressCallback, build_auth_status, get_provider_auth_info,
};
use crate::{Core, CoreDeps};

#[test]
fn test_list_auth_shapes_reply_from_fixture_store() {
    let temp_dir = tempfile::tempdir().unwrap();
    let auth_path = temp_dir.path().join("auth.json");
    let mut store = AuthStore::new_empty(&auth_path);

    // Active, valid account
    store.upsert(
        "openai",
        Account {
            label: "openai-main".to_string(),
            kind: "oauth".to_string(),
            access: "openai-access-token".to_string(),
            refresh: Some("refresh-tok".to_string()),
            expires_at: Some((pled_harness_types::now_ms() / 1000) as i64 + 3600),
            email: Some("user@example.com".to_string()),
            extra: serde_json::Map::new(),
        },
    );

    // Account needing attention (expired and no refresh token)
    store.upsert(
        "kimi-code",
        Account {
            label: "kimi-expired".to_string(),
            kind: "oauth".to_string(),
            access: "kimi-access-token".to_string(),
            refresh: None,
            expires_at: Some(1000), // Far in the past
            email: None,
            extra: serde_json::Map::new(),
        },
    );

    // Account needing attention (empty access token)
    store.upsert(
        "devin",
        Account {
            label: "devin-empty".to_string(),
            kind: "oauth".to_string(),
            access: "   ".to_string(),
            refresh: None,
            expires_at: None,
            email: None,
            extra: serde_json::Map::new(),
        },
    );

    let mut config_providers = BTreeMap::new();
    config_providers.insert(
        "openrouter".to_string(),
        ProviderConfig {
            kind: ProviderKind::OpenAi,
            base_url: "https://openrouter.ai/api/v1".to_string(),
            api_key: Some("sk-or-test".to_string()),
            ..ProviderConfig::default()
        },
    );

    let auth_infos = build_auth_status(&store, &config_providers);

    // 1. Check openai: Configured, OAuth, accounts list, active set
    let openai = auth_infos
        .iter()
        .find(|i| i.id == "openai")
        .expect("openai exists");
    assert_eq!(openai.display_name, "OpenAI");
    assert_eq!(openai.auth_kind, "oauth");
    assert!(openai.recommended);
    assert_eq!(openai.state, AuthState::Configured);
    assert_eq!(openai.accounts, vec!["openai-main"]);
    assert_eq!(openai.active.as_deref(), Some("openai-main"));

    // 2. Check kimi-code: NeedsAttention due to expired token
    let kimi = auth_infos
        .iter()
        .find(|i| i.id == "kimi-code")
        .expect("kimi-code exists");
    match &kimi.state {
        AuthState::NeedsAttention { reason } => {
            assert!(reason.contains("expired"));
        }
        other => panic!("expected NeedsAttention, got {other:?}"),
    }

    // 3. Check devin: NeedsAttention due to empty credentials
    let devin = auth_infos
        .iter()
        .find(|i| i.id == "devin")
        .expect("devin exists");
    match &devin.state {
        AuthState::NeedsAttention { reason } => {
            assert!(reason.contains("empty credentials"));
        }
        other => panic!("expected NeedsAttention, got {other:?}"),
    }

    // 4. Check openrouter: Configured via config api_key
    let openrouter = auth_infos
        .iter()
        .find(|i| i.id == "openrouter")
        .expect("openrouter exists");
    assert_eq!(openrouter.state, AuthState::Configured);

    // 5. Check ollama: Local endpoint is always Configured
    let ollama = auth_infos
        .iter()
        .find(|i| i.id == "ollama")
        .expect("ollama exists");
    assert_eq!(ollama.auth_kind, "local");
    assert_eq!(ollama.state, AuthState::Configured);

    // 6. Check custom / unconfigured provider: NotConfigured
    let custom = auth_infos
        .iter()
        .find(|i| i.id == "custom")
        .expect("custom exists");
    assert_eq!(custom.state, AuthState::NotConfigured);

    // 7. Single lookup helper
    let single = get_provider_auth_info(&store, &config_providers, "openai");
    assert!(single.is_some());
    assert_eq!(single.unwrap().id, "openai");
}

struct FakeAuthDriver {
    fail: bool,
}

#[async_trait::async_trait]
impl AuthDriver for FakeAuthDriver {
    async fn login(
        &self,
        provider: &str,
        on_progress: ProgressCallback,
    ) -> Result<LoginOutcome, String> {
        on_progress(Progress::OpenUrl {
            url: format!("https://{provider}.example.com/oauth"),
            opened: true,
        });
        tokio::time::sleep(Duration::from_millis(10)).await;
        on_progress(Progress::Waiting);
        tokio::time::sleep(Duration::from_millis(10)).await;
        on_progress(Progress::Exchanging);
        tokio::time::sleep(Duration::from_millis(10)).await;

        if self.fail {
            return Err("authentication failed by provider".to_string());
        }

        Ok(LoginOutcome {
            provider: provider.to_string(),
            account: Account {
                label: format!("{provider}-new"),
                kind: "oauth".to_string(),
                access: "token-new-12345".to_string(),
                refresh: Some("refresh-new".to_string()),
                expires_at: Some((pled_harness_types::now_ms() / 1000) as i64 + 3600),
                email: Some("test@example.com".to_string()),
                extra: serde_json::Map::new(),
            },
        })
    }

    async fn access_token(&self, _provider: &str) -> Result<String, String> {
        Ok("fake-access-token".to_string())
    }
}

async fn build_test_core(paths: Paths) -> Arc<Core> {
    build_test_core_with(paths, pled_harness_provider::MockProvider::new("mock")).await
}

async fn build_test_core_with(
    paths: Paths,
    mock: pled_harness_provider::MockProvider,
) -> Arc<Core> {
    paths.ensure_dirs().unwrap();
    let config = Arc::new(Config {
        provider: ProviderDefaults::default(),
        ..Config::default()
    });
    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(mock));
    reg.set_default_route(Some(pled_harness_types::ModelRoute::new(
        "mock",
        "mock-model",
    )));
    let providers = Arc::new(reg);
    let tools = ToolRegistry::new();
    let tasks = TaskManager::new(paths.spool_dir(), config.exec.clone());
    let mcp = McpPool::new(BTreeMap::new(), Some(paths.mcp_cache_dir()), None);
    let ui_sink = Arc::new(FakeUiSink);
    let plugins = Arc::new(pled_harness_plugin::PluginHost::load(&config.plugins, ui_sink).await);
    let marketplace = Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
        Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
        paths.cache_dir.join("marketplace"),
        pled_harness_plugin::PluginHost::install_dir(&config.plugins),
        3600,
    ));
    let store = Store::open(&paths.db_file()).unwrap();
    let skills = Arc::new(pled_harness_skills::SkillRegistry::default());

    let deps = CoreDeps {
        config,
        paths,
        providers,
        tools,
        tasks,
        mcp,
        plugins,
        marketplace,
        store,
        app_version: "0.1.3".to_string(),
        skills,
    };

    Core::new(deps).await
}

struct FakeUiSink;
impl pled_harness_plugin::UiSink for FakeUiSink {
    fn toast(&self, _text: &str) {}
    fn status(&self, _text: &str) {}
}

#[tokio::test]
async fn test_login_emits_progress_events_in_order_and_persists_on_success() {
    let temp_dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(temp_dir.path());

    let core = build_test_core(paths).await;
    core.set_auth_driver(Arc::new(FakeAuthDriver { fail: false }));

    // A session is opened only to give the login something to rebuild against; the
    // events themselves arrive on the daemon-wide channel.
    let _session_id = core
        .open_session(Attach::New {
            cwd: temp_dir.path().to_path_buf(),
            model: Some(pled_harness_types::ModelRoute::new("mock", "mock-model")),
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .expect("open session");

    // Login progress is a daemon-wide event: a client sees it without a session.
    let mut event_rx = core.subscribe_global();

    // Capture broadcast events in background
    let received_events = Arc::new(Mutex::new(Vec::new()));
    let rec_clone = Arc::clone(&received_events);
    let listen_handle = tokio::spawn(async move {
        while let Ok((_seq, event)) = event_rx.recv().await {
            let should_break = matches!(
                event,
                Event::LoginProgress {
                    stage: LoginStage::Done { .. } | LoginStage::Failed { .. },
                    ..
                }
            );
            rec_clone.lock().unwrap().push(event);
            if should_break {
                break;
            }
        }
    });

    // Request login
    let reply = core.handle_login("openai".to_string()).await;
    assert_eq!(reply, Reply::Ok);

    // Wait for the login flow task to finish
    let _ = tokio::time::timeout(Duration::from_secs(3), listen_handle).await;

    let events = received_events.lock().unwrap().clone();

    // Verify progress events in order: OpenUrl -> Waiting -> Exchanging -> AuthUpdated -> Done
    let mut stages = Vec::new();
    let mut got_auth_updated = false;

    for ev in events {
        match ev {
            Event::LoginProgress { provider, stage } => {
                assert_eq!(provider, "openai");
                stages.push(stage);
            }
            Event::AuthUpdated(info) => {
                assert_eq!(info.id, "openai");
                assert_eq!(info.active.as_deref(), Some("openai-new"));
                got_auth_updated = true;
            }
            _ => {}
        }
    }

    assert_eq!(stages.len(), 4);
    match &stages[0] {
        LoginStage::OpenUrl { url, opened } => {
            assert!(url.contains("openai.example.com"));
            assert!(*opened);
        }
        other => panic!("expected OpenUrl, got {other:?}"),
    }
    assert_eq!(stages[1], LoginStage::Waiting);
    assert_eq!(stages[2], LoginStage::Exchanging);
    assert_eq!(
        stages[3],
        LoginStage::Done {
            label: "openai-new".to_string()
        }
    );
    assert!(got_auth_updated);

    // Verify account was persisted in the store
    let store = core.load_auth_store();
    let acc = store.get("openai").expect("openai persisted in store");
    assert_eq!(acc.label, "openai-new");
    assert_eq!(acc.access, "token-new-12345");

    // Verify provider was rebuilt in registry
    let reg = core.providers();
    assert!(reg.get("openai").is_some());
}

#[tokio::test]
async fn test_login_failure_emits_failed_stage() {
    let temp_dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(temp_dir.path());

    let core = build_test_core(paths).await;
    core.set_auth_driver(Arc::new(FakeAuthDriver { fail: true }));

    let _session_id = core
        .open_session(Attach::New {
            cwd: temp_dir.path().to_path_buf(),
            model: Some(pled_harness_types::ModelRoute::new("mock", "mock-model")),
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .expect("open session");

    // Login progress is a daemon-wide event: a client sees it without a session.
    let mut event_rx = core.subscribe_global();
    let received_events = Arc::new(Mutex::new(Vec::new()));
    let rec_clone = Arc::clone(&received_events);

    let listen_handle = tokio::spawn(async move {
        while let Ok((_seq, event)) = event_rx.recv().await {
            let should_break = matches!(
                event,
                Event::LoginProgress {
                    stage: LoginStage::Failed { .. },
                    ..
                }
            );
            rec_clone.lock().unwrap().push(event);
            if should_break {
                break;
            }
        }
    });

    let reply = core.handle_login("openai".to_string()).await;
    assert_eq!(reply, Reply::Ok);

    let _ = tokio::time::timeout(Duration::from_secs(3), listen_handle).await;
    let events = received_events.lock().unwrap().clone();

    let last_stage = events
        .into_iter()
        .filter_map(|ev| match ev {
            Event::LoginProgress { stage, .. } => Some(stage),
            _ => None,
        })
        .next_back()
        .expect("received progress stage");

    match last_stage {
        LoginStage::Failed { message } => {
            assert!(message.contains("authentication failed"));
        }
        other => panic!("expected Failed stage, got {other:?}"),
    }
}

#[tokio::test]
async fn test_logout_and_set_auth_account() {
    let temp_dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(temp_dir.path());

    let core = build_test_core(paths).await;

    // Seed store with two accounts
    let mut store = core.load_auth_store();
    store.upsert(
        "openai",
        Account {
            label: "openai-1".to_string(),
            kind: "oauth".to_string(),
            access: "tok-1".to_string(),
            refresh: None,
            expires_at: None,
            email: None,
            extra: serde_json::Map::new(),
        },
    );
    store.upsert(
        "openai",
        Account {
            label: "openai-2".to_string(),
            kind: "oauth".to_string(),
            access: "tok-2".to_string(),
            refresh: None,
            expires_at: None,
            email: None,
            extra: serde_json::Map::new(),
        },
    );
    store.save().unwrap();

    // 1. Set active account to openai-2
    let reply = core
        .handle_set_auth_account("openai".to_string(), "openai-2".to_string())
        .await;
    match reply {
        Reply::AuthStatus { providers } => {
            let openai = providers.iter().find(|p| p.id == "openai").unwrap();
            assert_eq!(openai.active.as_deref(), Some("openai-2"));
        }
        other => panic!("expected AuthStatus, got {other:?}"),
    }

    // 2. Logout one account (openai-1)
    let reply = core
        .handle_logout("openai".to_string(), Some("openai-1".to_string()))
        .await;
    match reply {
        Reply::AuthStatus { providers } => {
            let openai = providers.iter().find(|p| p.id == "openai").unwrap();
            assert_eq!(openai.accounts, vec!["openai-2"]);
            assert_eq!(openai.active.as_deref(), Some("openai-2"));
        }
        other => panic!("expected AuthStatus, got {other:?}"),
    }

    // 3. Logout all accounts for openai
    let reply = core.handle_logout("openai".to_string(), None).await;
    match reply {
        Reply::AuthStatus { providers } => {
            let openai = providers.iter().find(|p| p.id == "openai").unwrap();
            assert!(openai.accounts.is_empty());
            assert_eq!(openai.active, None);
            assert_eq!(openai.state, AuthState::NotConfigured);
        }
        other => panic!("expected AuthStatus, got {other:?}"),
    }
}

/// A logout (like a login or an account switch) changes which providers serve
/// models, so attached clients get the new catalog without asking again —
/// that is what unlocks or locks a group in an open model palette.
#[tokio::test]
async fn test_auth_change_pushes_the_catalog_to_attached_sessions() {
    let temp_dir = tempfile::tempdir().unwrap();
    let core = build_test_core(Paths::under(temp_dir.path())).await;
    let _session_id = core
        .open_session(Attach::New {
            cwd: temp_dir.path().to_path_buf(),
            model: Some(pled_harness_types::ModelRoute::new("mock", "mock-model")),
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .expect("open session");
    let mut events = core.subscribe_global();

    let _ = core.handle_logout("claude".to_string(), None).await;

    let models_updated = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match events.recv().await {
                Ok((_, Event::ModelsUpdated { .. })) => return true,
                Ok(_) => continue,
                Err(_) => return false,
            }
        }
    })
    .await
    .unwrap_or(false);
    assert!(models_updated, "a logout must push ModelsUpdated");
}

/// The rebuild after a sign-in swaps the credential, not the cached catalog:
/// the announcement fetches that provider's catalog again, so a fresh TTL on
/// the old account's list cannot ship it to the clients.
#[tokio::test]
async fn test_the_announced_catalog_is_fetched_again_not_served_from_cache() {
    let temp_dir = tempfile::tempdir().unwrap();
    let fresh = pled_harness_types::ModelInfo {
        route: pled_harness_types::ModelRoute::new("mock", "new-account-model"),
        display_name: "New".to_string(),
        context_window: None,
        supports_reasoning: false,
        supports_vision: false,
        supported_efforts: None,
        pricing: None,
        ..pled_harness_types::ModelInfo::default()
    };
    let mock = pled_harness_provider::MockProvider::new("mock");
    mock.set_models(vec![fresh.clone()]);
    let core = build_test_core_with(Paths::under(temp_dir.path()), mock).await;
    let stale = pled_harness_types::ModelInfo {
        route: pled_harness_types::ModelRoute::new("mock", "old-account-model"),
        ..fresh.clone()
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    core.providers()
        .catalog_cache()
        .seed_memory_cache("mock", now, vec![stale]);
    let _session_id = core
        .open_session(Attach::New {
            cwd: temp_dir.path().to_path_buf(),
            model: Some(pled_harness_types::ModelRoute::new("mock", "mock-model")),
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .expect("open session");
    let mut events = core.subscribe_global();

    core.announce_catalog("mock");

    let models = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match events.recv().await {
                Ok((_, Event::ModelsUpdated { models })) => return Some(models),
                Ok(_) => continue,
                Err(_) => return None,
            }
        }
    })
    .await
    .ok()
    .flatten()
    .expect("ModelsUpdated");
    // The daemon rates every row (tier, estimated) before pushing it; the route is what was fetched.
    let routes: Vec<_> = models.iter().map(|m| &m.route).collect();
    assert_eq!(routes, vec![&fresh.route]);
}

async fn spawn_models_mock_server(
    expected_key: &'static str,
) -> (u16, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind mock models server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = tokio::spawn(async move {
        for _ in 0..8 {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let mut buf = [0u8; 4096];
            let Ok(n) = stream.read(&mut buf).await else {
                continue;
            };
            let req = String::from_utf8_lossy(&buf[..n]);
            let expected_hdr = format!("authorization: bearer {expected_key}");
            let authorized = req
                .lines()
                .any(|l| l.trim().to_ascii_lowercase() == expected_hdr);
            let (status, body) = if authorized {
                (
                    "200 OK",
                    r#"{"object":"list","data":[{"id":"test-model-1","object":"model"}]}"#,
                )
            } else {
                (
                    "401 Unauthorized",
                    r#"{"error":{"message":"invalid api key"}}"#,
                )
            };
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes()).await;
            let _ = stream.flush().await;
        }
    });
    (port, handle)
}

#[tokio::test]
async fn test_set_api_key_valid_empty_and_validation_failure() {
    let temp_dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(temp_dir.path());
    let (port, _server) = spawn_models_mock_server("sk-good-secret-123").await;

    // Configure opencode-go to point at our local mock server.
    let mut prov_table = pled_harness_config::toml::Table::new();
    prov_table.insert(
        "kind".to_string(),
        pled_harness_config::toml::Value::String("openai".to_string()),
    );
    prov_table.insert(
        "base_url".to_string(),
        pled_harness_config::toml::Value::String(format!("http://127.0.0.1:{port}/v1")),
    );
    prov_table.insert(
        "catalog".to_string(),
        pled_harness_config::toml::Value::Boolean(true),
    );
    pled_harness_config::update_config_value(
        &paths,
        "providers.opencode-go",
        pled_harness_config::toml::Value::Table(prov_table),
    )
    .expect("write providers.toml");

    let core = build_test_core(paths).await;
    let mut global_rx = core.subscribe_global();

    // 1. Empty / whitespace key is rejected and stores nothing
    let empty_reply = core
        .handle_set_api_key(
            "opencode-go".to_string(),
            "   ".to_string(),
            false,
            BTreeMap::new(),
        )
        .await;
    match empty_reply {
        Reply::Error { message } => assert!(message.contains("empty"), "got: {message}"),
        other => panic!("expected Reply::Error for empty key, got {other:?}"),
    }
    assert!(core.load_auth_store().get("opencode-go").is_none());

    // 2. Bad key fails /models validation (401) and stores nothing
    let bad_reply = core
        .handle_set_api_key(
            "opencode-go".to_string(),
            "sk-wrong-key".to_string(),
            false,
            BTreeMap::new(),
        )
        .await;
    match bad_reply {
        Reply::Error { message } => {
            assert!(message.contains("401"), "expected 401 in error: {message}");
            assert!(
                !message.contains("sk-wrong-key"),
                "error must never echo the key: {message}"
            );
        }
        other => panic!("expected Reply::Error for bad key, got {other:?}"),
    }
    assert!(
        core.load_auth_store().get("opencode-go").is_none(),
        "failed validation must not persist anything"
    );

    // 3. Valid key passes validation, persists, rebuilds provider, emits AuthUpdated, replies AuthStatus
    let ok_reply = core
        .handle_set_api_key(
            "opencode-go".to_string(),
            "sk-good-secret-123".to_string(),
            false,
            BTreeMap::new(),
        )
        .await;
    match ok_reply {
        Reply::AuthStatus { providers } => {
            let info = providers
                .iter()
                .find(|p| p.id == "opencode-go")
                .expect("opencode-go in AuthStatus");
            assert_eq!(info.state, AuthState::Configured);
            assert_eq!(info.active.as_deref(), Some("opencode-go-api-key"));
        }
        other => panic!("expected Reply::AuthStatus, got {other:?}"),
    }

    let stored = core
        .load_auth_store()
        .get("opencode-go")
        .cloned()
        .expect("key stored in auth.json");
    assert_eq!(stored.kind, "api_key");
    assert_eq!(stored.access, "sk-good-secret-123");

    // Provider is registered and can list models using the stored key
    let provider = core
        .providers()
        .get("opencode-go")
        .expect("provider rebuilt in registry");
    let models = provider
        .list_models()
        .await
        .expect("list_models with stored key");
    assert!(models.iter().any(|m| m.route.model == "test-model-1"));

    // AuthUpdated event emitted
    let auth_updated = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            match global_rx.recv().await {
                Ok((_, Event::AuthUpdated(info))) if info.id == "opencode-go" => return Some(info),
                Ok(_) => continue,
                Err(_) => return None,
            }
        }
    })
    .await
    .ok()
    .flatten()
    .expect("Event::AuthUpdated");
    assert_eq!(auth_updated.state, AuthState::Configured);
}

#[tokio::test]
async fn test_set_api_key_new_account_keeps_existing_key_and_dedupes() {
    let temp_dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(temp_dir.path());
    let (port, _server) = spawn_models_mock_server("sk-shared-key-456").await;
    let mut prov_table = pled_harness_config::toml::Table::new();
    prov_table.insert("kind".into(), "openai".into());
    prov_table.insert(
        "base_url".into(),
        format!("http://127.0.0.1:{port}/v1").into(),
    );
    prov_table.insert("catalog".into(), true.into());
    pled_harness_config::update_config_value(
        &paths,
        "providers.opencode-go",
        pled_harness_config::toml::Value::Table(prov_table),
    )
    .expect("write providers.toml");
    // The receiver already has its own key under the default label.
    let mut store = AuthStore::new_empty(paths.auth_file());
    store.upsert(
        "opencode-go",
        Account {
            label: "opencode-go-api-key".into(),
            kind: "api_key".into(),
            access: "sk-own-key".into(),
            refresh: None,
            expires_at: None,
            email: None,
            extra: serde_json::Map::new(),
        },
    );
    store.save().expect("seed auth.json");

    let core = build_test_core(paths).await;
    for _ in 0..2 {
        let reply = core
            .handle_set_api_key(
                "opencode-go".into(),
                "sk-shared-key-456".into(),
                true,
                BTreeMap::new(),
            )
            .await;
        assert!(matches!(reply, Reply::AuthStatus { .. }), "got {reply:?}");
    }

    let store = core.load_auth_store();
    let accounts: Vec<(&str, &str)> = store
        .accounts("opencode-go")
        .iter()
        .map(|a| (a.label.as_str(), a.access.as_str()))
        .collect();
    assert_eq!(
        accounts,
        [
            ("opencode-go-api-key", "sk-own-key"),
            ("opencode-go-api-key-2", "sk-shared-key-456"),
        ],
        "the shared key is added once, the own key survives"
    );
    assert_eq!(
        store.active_label("opencode-go"),
        Some("opencode-go-api-key-2")
    );
}

#[tokio::test]
async fn test_login_on_api_key_provider_returns_clear_message() {
    let temp_dir = tempfile::tempdir().unwrap();
    let core = build_test_core(Paths::under(temp_dir.path())).await;

    for id in ["opencode-go", "openrouter", "custom"] {
        let reply = core.handle_login(id.to_string()).await;
        match reply {
            Reply::Error { message } => {
                assert!(
                    message.contains("paste an API key in Settings → Providers"),
                    "expected Settings → Providers hint for '{id}', got: {message}"
                );
            }
            other => panic!("expected Reply::Error for '{id}', got {other:?}"),
        }
    }
}

#[tokio::test]
async fn test_custom_provider_config_entry_and_api_key_store() {
    let temp_dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(temp_dir.path());
    let (port, _server) = spawn_models_mock_server("sk-custom-key-99").await;

    let core = build_test_core(paths.clone()).await;

    // Persist `[providers.my-gateway]` through the standard config write path
    let mut table = pled_harness_config::toml::Table::new();
    table.insert(
        "kind".to_string(),
        pled_harness_config::toml::Value::String("openai".to_string()),
    );
    table.insert(
        "base_url".to_string(),
        pled_harness_config::toml::Value::String(format!("http://127.0.0.1:{port}/v1")),
    );
    table.insert(
        "catalog".to_string(),
        pled_harness_config::toml::Value::Boolean(true),
    );
    table.insert(
        "default_model".to_string(),
        pled_harness_config::toml::Value::String("test-model-1".to_string()),
    );
    pled_harness_config::update_config_value(
        &paths,
        "providers.my-gateway",
        pled_harness_config::toml::Value::Table(table),
    )
    .expect("persist custom provider");

    // Store & validate its API key via SetApiKey (daemon picks up providers.toml on disk)
    let reply = core
        .handle_set_api_key(
            "my-gateway".to_string(),
            "sk-custom-key-99".to_string(),
            false,
            BTreeMap::new(),
        )
        .await;
    match reply {
        Reply::AuthStatus { providers } => {
            let custom = providers
                .iter()
                .find(|p| p.id == "my-gateway")
                .expect("custom provider reported in AuthStatus");
            assert_eq!(custom.auth_kind, "api_key");
            assert_eq!(custom.state, AuthState::Configured);
        }
        other => panic!("expected Reply::AuthStatus, got {other:?}"),
    }

    assert!(core.providers().get("my-gateway").is_some());
    assert_eq!(
        core.config()
            .providers
            .get("my-gateway")
            .and_then(|p| p.default_model.as_deref()),
        Some("test-model-1")
    );
    assert!(
        core.config()
            .providers
            .get("my-gateway")
            .and_then(|p| p.api_key.as_ref())
            .is_none(),
        "API key must live in AuthStore, not providers.toml"
    );
}

async fn spawn_devin_mock_server() -> (u16, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind mock devin server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = tokio::spawn(async move {
        for _ in 0..8 {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let mut buf = [0u8; 4096];
            let Ok(n) = stream.read(&mut buf).await else {
                continue;
            };
            let req = String::from_utf8_lossy(&buf[..n]);
            let resp = if req.contains("devin-session-token$bad") {
                let body = r#"{"code":"unauthenticated","message":"invalid token"}"#;
                format!(
                    "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            } else if req.contains("devin-session-token$blocked") {
                let body = "Access denied: not available in your region";
                format!(
                    "HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            } else {
                "HTTP/1.1 200 OK\r\nContent-Type: application/proto\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
            };
            let _ = stream.write_all(resp.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
    });
    (port, handle)
}

#[tokio::test]
async fn test_set_api_key_devin_handles_401_region_block_and_multi_account() {
    let temp_dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(temp_dir.path());
    let (port, _server) = spawn_devin_mock_server().await;
    let base_url = format!("http://127.0.0.1:{port}");
    let mut extra = BTreeMap::new();
    extra.insert("api_server_url".to_string(), base_url.clone());

    let core = build_test_core(paths).await;

    // Public entrypoint still rejects loopback HTTP URLs (C2 SSRF defense).
    let rejected_loopback = core
        .handle_set_api_key(
            "devin".into(),
            "devin-session-token$bad".into(),
            true,
            extra.clone(),
        )
        .await;
    assert!(matches!(
        rejected_loopback,
        Reply::Error { ref message } if message.contains("https://")
    ));

    // 1. 401 is rejected and stores nothing.
    let bad = core
        .handle_set_devin_credential_allow_loopback_for_test(
            "devin-session-token$bad",
            true,
            extra.clone(),
        )
        .await;
    match bad {
        Reply::Error { message } => {
            assert!(message.contains("validation failed"), "{message}");
            assert!(!message.contains("devin-session-token$bad"), "{message}");
        }
        other => panic!("expected Reply::Error on 401, got {other:?}"),
    }
    assert!(core.load_auth_store().get("devin").is_none());

    // 2. Region block stores devin-1 (oauth shape) with NeedsAttention warning and rebuilds provider.
    let blocked = core
        .handle_set_devin_credential_allow_loopback_for_test(
            "devin-session-token$blocked",
            true,
            extra.clone(),
        )
        .await;
    match blocked {
        Reply::AuthStatus { providers } => {
            let info = providers
                .iter()
                .find(|p| p.id == "devin")
                .expect("devin in AuthStatus");
            assert_eq!(info.active.as_deref(), Some("devin-1"));
            match &info.state {
                AuthState::NeedsAttention { reason } => {
                    assert!(
                        reason.contains("not reachable from this network"),
                        "{reason}"
                    );
                    assert!(reason.contains("proxy"), "{reason}");
                }
                other => panic!("expected NeedsAttention on region block, got {other:?}"),
            }
        }
        other => panic!("expected Reply::AuthStatus on region block, got {other:?}"),
    }

    let first = core
        .load_auth_store()
        .get("devin")
        .cloned()
        .expect("devin-1 stored");
    assert_eq!(first.label, "devin-1");
    assert_eq!(first.kind, "oauth");
    assert_eq!(first.access, "devin-session-token$blocked");
    assert_eq!(
        first.extra.get("api_server_url").and_then(|v| v.as_str()),
        Some(base_url.as_str())
    );
    assert!(core.providers().get("devin").is_some());

    // 3. Second valid token adds devin-2 as active without overwriting devin-1.
    let ok = core
        .handle_set_devin_credential_allow_loopback_for_test(
            "devin-session-token$good",
            true,
            extra,
        )
        .await;
    match ok {
        Reply::AuthStatus { providers } => {
            let info = providers
                .iter()
                .find(|p| p.id == "devin")
                .expect("devin in AuthStatus");
            assert_eq!(info.active.as_deref(), Some("devin-2"));
            assert_eq!(info.state, AuthState::Configured);
        }
        other => panic!("expected Reply::AuthStatus, got {other:?}"),
    }

    let store = core.load_auth_store();
    let labels: Vec<&str> = store
        .accounts("devin")
        .iter()
        .map(|a| a.label.as_str())
        .collect();
    assert_eq!(labels, ["devin-1", "devin-2"]);
    assert_eq!(store.active_label("devin"), Some("devin-2"));
}

struct PortHoldingDriver {
    port: u16,
    bound_tx: Mutex<Option<tokio::sync::mpsc::UnboundedSender<Result<u32, String>>>>,
    attempt: std::sync::atomic::AtomicU32,
}

#[async_trait::async_trait]
impl AuthDriver for PortHoldingDriver {
    async fn login(
        &self,
        _provider: &str,
        on_progress: ProgressCallback,
    ) -> Result<LoginOutcome, String> {
        let attempt = self
            .attempt
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        let bound =
            pled_harness_auth::bind_callback_with(pled_harness_auth::PortPolicy::Exact(self.port))
                .map_err(|e| e.to_string());
        if let Some(tx) = self.bound_tx.lock().unwrap().as_ref() {
            let _ = tx.send(bound.as_ref().map(|_| attempt).map_err(Clone::clone));
        }
        let listener = bound?;
        on_progress(Progress::Waiting);
        let _params = listener
            .wait(Duration::from_secs(30), "never-sent-state")
            .await
            .map_err(|e| e.to_string())?;
        Err("unexpected callback".to_string())
    }

    async fn access_token(&self, _provider: &str) -> Result<String, String> {
        Ok("tok".to_string())
    }
}

/// A free port below every default ephemeral range (Linux 32768+, macOS and Windows 49152+).
/// The test releases the port and binds it again; a port from `bind(0)` can be handed to a
/// parallel test's ephemeral socket in between, which made the re-bind fail under load.
fn free_port_outside_ephemeral_range() -> u16 {
    let start = 20_000 + (std::process::id() % 10_000) as u16;
    (start..32_000)
        .chain(20_000..start)
        .find(|port| std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok())
        .expect("a free port in 20000..32000")
}

#[tokio::test]
async fn test_single_flight_login_aborts_previous_and_releases_port() {
    let port = free_port_outside_ephemeral_range();

    let (bound_tx, mut bound_rx) = tokio::sync::mpsc::unbounded_channel();
    let temp_dir = tempfile::tempdir().unwrap();
    let core = build_test_core(Paths::under(temp_dir.path())).await;
    core.set_auth_driver(Arc::new(PortHoldingDriver {
        port,
        bound_tx: Mutex::new(Some(bound_tx)),
        attempt: std::sync::atomic::AtomicU32::new(0),
    }));

    // 1. First Devin login binds the exact port and waits.
    assert_eq!(core.handle_login("devin".to_string()).await, Reply::Ok);
    let first = tokio::time::timeout(Duration::from_secs(2), bound_rx.recv())
        .await
        .expect("first login binds")
        .expect("attempt 1");
    assert_eq!(first, Ok(1));

    // Port is occupied while waiting.
    assert!(
        pled_harness_auth::bind_callback_with(pled_harness_auth::PortPolicy::Exact(port)).is_err(),
        "port must be occupied by the waiting login"
    );

    // 2. Starting a second Devin login aborts the first, frees the port, and binds it again.
    assert_eq!(core.handle_login("devin".to_string()).await, Reply::Ok);
    let second = tokio::time::timeout(Duration::from_secs(2), bound_rx.recv())
        .await
        .expect("second login binds same exact port")
        .expect("attempt 2");
    assert_eq!(second, Ok(2));

    // 3. CancelLogin aborts the waiting login and releases the port before returning.
    let mut global_rx = core.subscribe_global();
    assert_eq!(
        core.handle_cancel_login("devin".to_string()).await,
        Reply::Ok
    );

    // Immediately after CancelLogin returns, the exact port is free again.
    let rebound = pled_harness_auth::bind_callback_with(pled_harness_auth::PortPolicy::Exact(port))
        .expect("port must be released after CancelLogin");
    assert_eq!(rebound.port(), port);

    // CancelLogin emits LoginStage::Failed("Sign-in cancelled").
    let cancelled = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            match global_rx.recv().await {
                Ok((
                    _,
                    Event::LoginProgress {
                        provider,
                        stage: LoginStage::Failed { message },
                    },
                )) if provider == "devin" && message == "Sign-in cancelled" => return true,
                Ok(_) => continue,
                Err(_) => return false,
            }
        }
    })
    .await
    .unwrap_or(false);
    assert!(cancelled, "CancelLogin must emit Sign-in cancelled stage");
}

#[test]
fn test_external_cli_auth_status_mapping() {
    let temp_dir = tempfile::tempdir().unwrap();
    let store = AuthStore::new_empty(temp_dir.path().join("auth.json"));
    let config_providers = BTreeMap::new();

    // 1. Installed & signed_in=Some(true) -> Configured; installed & signed_in=Some(false) -> NeedsAttention.
    let mut statuses = BTreeMap::new();
    statuses.insert(
        "claude-sub".to_string(),
        pled_harness_transport::TransportStatus {
            installed: true,
            version: Some("2.1.0".to_string()),
            signed_in: Some(true),
            detail: "Claude Code 2.1.0 · claude.ai".to_string(),
            login_hint: "claude auth login".to_string(),
        },
    );
    statuses.insert(
        "antigravity".to_string(),
        pled_harness_transport::TransportStatus {
            installed: true,
            version: Some("1.0.0".to_string()),
            signed_in: Some(false),
            detail: "agy 1.0.0".to_string(),
            login_hint: "agy acp --login".to_string(),
        },
    );

    let infos =
        crate::auth::build_auth_status_with_transports(&store, &config_providers, &statuses);
    let claude = infos.iter().find(|i| i.id == "claude-sub").unwrap();
    assert_eq!(claude.auth_kind, "external_cli");
    assert_eq!(claude.state, AuthState::Configured);

    let agy = infos.iter().find(|i| i.id == "antigravity").unwrap();
    assert_eq!(agy.auth_kind, "external_cli");
    match &agy.state {
        AuthState::NeedsAttention { reason } => {
            assert!(
                reason.contains("agy acp --login"),
                "expected login hint in reason, got {reason:?}"
            );
        }
        other => panic!("expected NeedsAttention, got {other:?}"),
    }

    // 2. Installed & signed_in=None -> Configured; not installed -> NotConfigured.
    statuses.insert(
        "claude-sub".to_string(),
        pled_harness_transport::TransportStatus {
            installed: true,
            version: Some("2.1.0".to_string()),
            signed_in: None,
            detail: "Claude Code 2.1.0".to_string(),
            login_hint: "claude auth login".to_string(),
        },
    );
    statuses.insert(
        "antigravity".to_string(),
        pled_harness_transport::TransportStatus {
            installed: false,
            version: None,
            signed_in: None,
            detail: "agy not found".to_string(),
            login_hint: "agy acp --login".to_string(),
        },
    );

    let infos2 =
        crate::auth::build_auth_status_with_transports(&store, &config_providers, &statuses);
    assert_eq!(
        infos2.iter().find(|i| i.id == "claude-sub").unwrap().state,
        AuthState::Configured
    );
    assert_eq!(
        infos2.iter().find(|i| i.id == "antigravity").unwrap().state,
        AuthState::NotConfigured
    );
}

#[tokio::test]
async fn test_login_on_external_cli_returns_hint_without_oauth_flow() {
    let temp_dir = tempfile::tempdir().unwrap();
    let core = build_test_core(Paths::under(temp_dir.path())).await;

    for (id, expected) in [("claude-sub", "claude"), ("antigravity", "agy")] {
        let reply = core.handle_login(id.to_string()).await;
        match reply {
            Reply::Error { message } => {
                assert!(
                    message.contains(expected),
                    "expected CLI login hint containing {expected:?} for {id}, got: {message}"
                );
            }
            other => panic!("expected Reply::Error with login hint for {id}, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn corrupt_auth_json_returns_error_and_is_never_overwritten() {
    let temp_dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(temp_dir.path());
    std::fs::create_dir_all(paths.auth_file().parent().unwrap()).unwrap();
    std::fs::write(paths.auth_file(), "{{{").unwrap();
    let core = build_test_core(paths.clone()).await;

    let list_reply = core.handle_list_auth().await;
    assert!(
        matches!(list_reply, Reply::Error { ref message } if message.contains("corrupt")),
        "expected corrupt error on list_auth, got {list_reply:?}"
    );
    let set_reply = core
        .handle_set_api_key(
            "openai-api".to_string(),
            "sk-test-123456".to_string(),
            false,
            BTreeMap::new(),
        )
        .await;
    assert!(
        matches!(set_reply, Reply::Error { ref message } if message.contains("corrupt")),
        "expected corrupt error on set_api_key, got {set_reply:?}"
    );
    let logout_reply = core.handle_logout("openai-api".to_string(), None).await;
    assert!(
        matches!(logout_reply, Reply::Error { ref message } if message.contains("corrupt")),
        "expected corrupt error on logout, got {logout_reply:?}"
    );
    assert_eq!(std::fs::read_to_string(paths.auth_file()).unwrap(), "{{{");
}
