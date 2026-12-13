//! A real bash tool, CLI binary and daemon connection. No user daemon or provider.
#![cfg(any(target_os = "linux", target_os = "macos", windows))]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use pled_harness_config::Paths;
use pled_harness_core::{Core, CoreDeps, host::SessionHost};
use pled_harness_daemon::connection::{ServerControl, serve_connection};
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_plugin::marketplace::{HttpFetcher, Marketplace, cache::DEFAULT_TTL_SECS};
use pled_harness_provider::{MockProvider, ProviderRegistry};
use pled_harness_store::Store;
use pled_harness_tools::{Tool, ToolCtx, ToolError, builtin::bash::BashTool};
use pled_harness_types::{
    AgentId, Attach, CallId, Config, McpMode, McpServerConfig, Mode, ModelRoute, SandboxMode,
    SandboxNetwork,
};
use serde_json::json;

#[test]
fn session_cli_neither_loads_broken_config_nor_creates_profile_dirs() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    std::fs::write(home.join("config.toml"), "[broken").unwrap();
    for (language, expected) in [("en", "JSON object"), ("ru", "JSON-объект")] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_pled"))
            .env("PLED_HOME", home)
            .env("PLED_SESSION", "ses_test")
            .env("PLED_SOCKET", home.join("not-listening"))
            .env("PLED_LANGUAGE", language)
            .args(["mcp", "call", "fake", "echo", "--json", "[]"])
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && error.contains(expected),
            "{error}"
        );
        assert_eq!(std::fs::read_dir(home).unwrap().count(), 1);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bash_reaches_the_session_pool_on_a_custom_endpoint() {
    run_case(SandboxMode::Default, SandboxNetwork::Off).await;
    for network in [SandboxNetwork::Off, SandboxNetwork::Allowlist] {
        run_case(SandboxMode::Strict, network).await;
    }
}

async fn run_case(mode: SandboxMode, network: SandboxNetwork) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::under(tmp.path());
    paths.ensure_dirs().unwrap();
    let project = tmp.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let socket = tmp.path().join("custom.sock");
    let listener = pled_harness_daemon::server::bind_socket(&socket)
        .await
        .unwrap();
    let exe = Path::new(env!("CARGO_BIN_EXE_pled"));
    #[cfg(windows)]
    pled_harness_exec::shell::set_shell_worker(exe.to_owned());
    let fake = env!("CARGO_BIN_EXE_pled-fake-mcp-cli");
    // Cargo hard-links its binaries. An ACL grant must target a single-link file.
    #[cfg(windows)]
    let fake = {
        let copy = tmp.path().join("fake.exe");
        std::fs::copy(fake, &copy).unwrap();
        copy.to_str().unwrap().to_owned()
    };
    #[cfg(windows)]
    let fake = fake.as_str();
    let mut config = Config::default();
    #[cfg(windows)]
    {
        config.sandbox.presets.rust = false;
    }
    config.provider.default = Some("mock/mock-model".into());
    config.memory.enabled = false;
    config.sandbox.mode = mode;
    config.sandbox.network = network;
    config.sandbox.network_allow = vec!["example.invalid".into()];
    config.sandbox.allow_read = vec![fake.into()];
    let server = McpServerConfig {
        command: fake.into(),
        mode: Some(McpMode::Cli),
        timeout_secs: 10,
        ..Default::default()
    };
    let mcp = McpPool::new(BTreeMap::from([("fake".into(), server)]), None, None);
    let mut providers = ProviderRegistry::empty();
    providers.insert(Arc::new(MockProvider::new("mock")));
    providers.set_default_route(Some(ModelRoute::new("mock", "mock-model")));
    let store = Store::open_in_memory().unwrap();
    let core = Core::new(CoreDeps {
        marketplace: Arc::new(Marketplace::new(
            Arc::new(HttpFetcher::new()),
            paths.cache_dir.join("marketplace"),
            paths.cache_dir.join("plugins"),
            DEFAULT_TTL_SECS,
        )),
        tasks: TaskManager::new(paths.spool_dir(), config.exec.clone()),
        config: Arc::new(config),
        paths: paths.clone(),
        providers: Arc::new(providers),
        tools: Default::default(),
        mcp: mcp.clone(),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store: store.clone(),
        app_version: pled_harness_config::APP_VERSION.into(),
        skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
    })
    .await;
    core.configure_mcp_cli(socket.clone(), exe.to_owned())
        .unwrap();
    core.probe_os_sandbox().await;
    let id = core
        .open_session(Attach::New {
            cwd: project.clone(),
            model: None,
            effort: None,
            mode: Some(Mode::Bypass),
        })
        .await
        .unwrap();
    let session = core.session(&id).unwrap();
    let policy = session.sandbox.policy();
    let os = pled_harness_sandbox::probe_os_sandbox();
    eprintln!("MCP CLI: {mode:?}, network={:?}, {os:?}", policy.network);
    assert_eq!(policy.mode, mode);
    assert_eq!(
        session.sandbox.launch().unwrap().bridge.is_some(),
        network == SandboxNetwork::Allowlist
    );
    #[cfg(unix)]
    if mode == SandboxMode::Strict {
        assert!(policy.read_only_roots.contains(&socket));
        assert!(policy.read_only_roots.iter().any(|root| root == exe));
        assert!(!policy.read_only_roots.contains(&paths.socket_path()));
        assert!(
            !policy
                .read_only_roots
                .iter()
                .any(|root| exe.parent().unwrap().starts_with(root))
        );
        assert!(
            !mcp.sandbox()
                .unwrap()
                .policy
                .read_only_roots
                .contains(&socket)
        );
    }
    let control = ServerControl {
        shutdown: Default::default(),
        graceful_shutdown: Default::default(),
        connections: Default::default(),
        app_version: pled_harness_config::APP_VERSION.into(),
        pid: std::process::id(),
        paths,
        disconnected: Default::default(),
        attach_store: store,
        remote: Default::default(),
    };
    let mut ctx = ToolCtx {
        session: id,
        agent: AgentId::main(),
        agent_name: "main".into(),
        call_id: CallId::new("cli"),
        cwd: project,
        mode: Mode::Bypass,
        host: Arc::new(SessionHost {
            session: session.clone(),
            agent: AgentId::main(),
        }),
        cancel: Default::default(),
        output_cap_chars: 4096,
        exec_yield_after: Duration::from_secs(15),
        exec_default_timeout: Duration::from_secs(15),
        tool_name: None,
        tool_kind: None,
        tools: Default::default(),
    };
    let bash = BashTool::default();
    let daemon = tokio::spawn({
        let core = core.clone();
        async move {
            loop {
                let stream = listener.accept().await.unwrap();
                serve_connection(stream, core.clone(), control.clone()).await;
            }
        }
    });
    for (command, expected) in [
        ("pled mcp list", "fake ("),
        ("pled mcp describe fake", "echo: Echoes arguments"),
        (
            r#"pled mcp call fake echo --json '{"text":"through socket"}'"#,
            r#""text": "through socket""#,
        ),
    ] {
        let result = bash.call(json!({"command":command}), &ctx).await;
        if policy.os_sandbox_required()
            && !os.is_available()
            && let Some(reason) = os.reason()
        {
            // Hosts that forbid nesting must fail closed, never use a bare shell.
            assert!(
                matches!(&result, Err(ToolError::Failed(error)) if error.contains(reason)),
                "{command}: {result:?}"
            );
            continue;
        }
        let result = result.unwrap();
        assert!(
            !result.is_error && result.content.contains(expected),
            "{mode:?} {network:?} {command}: {}",
            result.content
        );
    }
    #[cfg(windows)]
    if network == SandboxNetwork::Allowlist {
        let denied = bash.call(json!({"command": r#"curl.exe -q -isS --max-time 5 -x "$HTTPS_PROXY" http://denied.invalid/"#}), &ctx).await.unwrap();
        assert!(
            denied.content.contains("403 Forbidden")
                && denied
                    .content
                    .contains("destination not in the network allowlist"),
            "{}",
            denied.content
        );
        allowed_loopback(&session, &ctx).await;
    }
    #[cfg(windows)]
    if os.is_available() {
        // A chain gets no task pipe. It must not be able to use the daemon pipe.
        let result = bash
            .call(json!({"command":"echo before && pled mcp list"}), &ctx)
            .await
            .unwrap();
        assert!(
            result.is_error && result.content.contains("os error 5"),
            "{}",
            result.content
        );
    }
    session.set_mode(Mode::Plan);
    ctx.mode = Mode::Plan;
    for command in [
        "pled mcp call fake echo",
        "echo ok && pled mcp call fake echo",
    ] {
        let result = bash.call(json!({"command":command}), &ctx).await;
        assert!(
            matches!(result, Err(ToolError::Denied(_))),
            "{command}: {result:?}"
        );
    }
    daemon.abort();
    core.shutdown().await;
}

// The production proxy must never route to loopback. Use a test-only upstream
// and port for the positive case, so a real pled worker needs no Internet.
#[cfg(windows)]
async fn allowed_loopback(session: &pled_harness_core::Session, ctx: &ToolCtx) {
    use pled_harness_exec::{TaskSpec, WaitResult};
    use pled_harness_net::sandbox_proxy::{ProxyConfig, SandboxProxy};
    use pled_harness_sandbox::{NetBridge, NetworkPolicy, SandboxLaunch};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let server = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = server.local_addr().unwrap().port();
    let hosts = vec!["localhost".to_owned()];
    let mut config = ProxyConfig::new(hosts.clone());
    config.ports = vec![port];
    config.allow_local_addresses = true;
    let proxy = SandboxProxy::start(config).unwrap();
    let mut policy = (*session.sandbox.policy()).clone();
    policy.network = NetworkPolicy::Allowlist(hosts);
    let mut spec = TaskSpec::new(
        ctx.session.clone(),
        AgentId::main(),
        format!(
            r#"curl.exe -q -sS --max-time 5 --noproxy '' -x "$HTTPS_PROXY" http://localhost:{port}/"#
        ),
        &ctx.cwd,
    );
    spec.sandbox = Some(Arc::new(SandboxLaunch::new(
        Arc::new(policy),
        Some(NetBridge::loopback(proxy.port())),
    )));
    let task = session.tasks.spawn(spec).await.unwrap();
    let (mut client, _) = tokio::time::timeout(Duration::from_secs(8), server.accept())
        .await
        .unwrap()
        .unwrap();
    let mut head = [0; 16];
    client.read_exact(&mut head).await.unwrap();
    assert_eq!(&head, b"GET / HTTP/1.1\r\n");
    client
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\nallowed")
        .await
        .unwrap();
    let WaitResult::Ended(done) = session
        .tasks
        .wait(&task.id, Duration::from_secs(8), false)
        .await
    else {
        panic!("curl did not exit")
    };
    let text = std::fs::read_to_string(done.output_path).unwrap();
    assert_eq!(text, "allowed");
}
