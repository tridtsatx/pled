//! Real IPC and HTTP boundaries. A child test process isolates the environment and
//! the process-wide telemetry and DNS runtimes, including between the two homes.
use super::*;
use pled_harness_types::{
    AgentId, ContentBlock, MemoryEmbedder, MemoryOp, ModelTier, NetworkPolicy, ProviderWait,
    SandboxMode, TurnStop,
};
use tokio::net::TcpListener;

#[tokio::test]
async fn offline_daemon() {
    if let Ok(trap) = std::env::var("H06_TRAP") {
        tokio::time::timeout(Duration::from_secs(15), exercise(&trap))
            .await
            .expect("offline IPC flow stalled");
        return;
    }
    for case in [
        "empty",
        "configured",
        "replay",
        "invalid-port",
        "bad-script",
        "gui",
        "odd",
        "even",
    ] {
        let home = tempfile::tempdir().unwrap();
        let trap = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = trap.local_addr().unwrap();
        let replay = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", "h06_offline::offline_daemon", "--nocapture"])
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", home.path())
            .env("PLED_HOME", home.path())
            .env("H06_TRAP", addr.to_string())
            .env("H06_CASE", case);
        let source = match case {
            "gui" => Some(include_str!(
                "../../../../docs/testing/mock/gui-acceptance.toml"
            )),
            "odd" => Some("[long]\nmessages=25"),
            "even" => Some("[long]\nmessages=26"),
            // A script alone must not interfere with the replay transport.
            "bad-script" | "replay" => Some("repeet = true"),
            _ => None,
        };
        if let Some(source) = source {
            let path = home.path().join("mock.toml");
            std::fs::write(&path, source).unwrap();
            child.env("PLED_MOCK_SCRIPT", path);
        }
        // Catch even the compiled-in HTTPS defaults in a completely empty home.
        for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
            child.env(name, format!("http://{addr}"));
        }
        if case != "empty" {
            // The GUI script runs bash even on hosts without an OS sandbox.
            let mode = if case == "gui" { "default" } else { "strict" };
            std::fs::write(
                home.path().join("config.toml"),
                format!(
                    r#"
[telemetry]
enabled = true
heartbeat = true
url = "http://{addr}"
[update]
check = true
auto = true
base_url = "http://{addr}"
[plugins]
marketplace = "https://{addr}/marketplace.json"
[memory]
embedder = "provider"
embedding_model = "pgo/example"
[sandbox]
mode = "{mode}"
network = "allowlist"
network_allow = ["example.com"]
[network.autotune]
prewarm = true
[network.dns]
mode = "custom"
[[network.dns.custom]]
name = "trap"
url = "https://{addr}/dns-query"
[remote]
enabled = true
relay_url = "ws://{addr}/v1/relay"
[mcp.servers.eager]
url = "http://{addr}/mcp"
lazy = false
"#
                ),
            )
            .unwrap();
            std::fs::write(
                home.path().join("providers.toml"),
                format!(
                    r#"
[providers.pgo]
kind = "openai"
base_url = "http://{addr}/v1"
proxy = "http://{addr}"
catalog = true
default_model = "example"
"#
                ),
            )
            .unwrap();
        }
        match case {
            "replay" => child.env(
                "PLED_PGO_REPLAY_PORT",
                replay.local_addr().unwrap().port().to_string(),
            ),
            "invalid-port" => child.env("PLED_PGO_REPLAY_PORT", "0"),
            _ => child.env("PLED_MOCK_PROVIDER", "1"),
        };
        let mut exit = tokio::task::spawn_blocking(move || child.output().unwrap());
        let mut requests = Vec::new();
        let mut connections = 0;
        let output = loop {
            tokio::select! {
                biased;
                incoming = trap.accept() => {
                    drop(incoming.unwrap());
                    connections += 1;
                }
                incoming = replay.accept() => {
                    let (stream, _) = incoming.unwrap();
                    requests.push(answer_replay(stream).await);
                }
                result = &mut exit => break result.unwrap(),
            }
        };
        assert_eq!(connections, 0, "{case}: unwanted outbound connections");
        assert!(
            output.status.success(),
            "{case}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        if case == "replay" {
            assert!(
                requests
                    .iter()
                    .any(|line| line.starts_with("POST /v1/chat/completions "))
            );
        } else {
            assert!(requests.is_empty());
        }
    }
}

async fn answer_replay(stream: tokio::net::TcpStream) -> String {
    use tokio::io::AsyncReadExt;
    let mut reader = BufReader::new(stream);
    let mut method = String::new();
    reader.read_line(&mut method).await.unwrap();
    let mut length = 0;
    loop {
        let mut line = String::new();
        assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        if let Some(size) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = size.trim().parse().unwrap();
        }
    }
    reader.read_exact(&mut vec![0; length]).await.unwrap();
    let (kind, body) = if method.starts_with("GET /v1/models ") {
        ("application/json", r#"{"data":[{"id":"example"}]}"#)
    } else {
        assert!(method.starts_with("POST /v1/chat/completions "), "{method}");
        (
            "text/event-stream",
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"replayed\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
        )
    };
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    reader
        .get_mut()
        .write_all(response.as_bytes())
        .await
        .unwrap();
    method
}

async fn exercise(trap: &str) {
    let paths = pled_harness_config::Paths::discover();
    let socket = paths.socket_path();
    let config = Arc::new(pled_harness_config::load(&paths).unwrap());
    let opts = DaemonOptions {
        paths: paths.clone(),
        config: config.clone(),
        socket: socket.clone(),
        app_version: "test".into(),
    };
    let port = std::env::var("PLED_PGO_REPLAY_PORT").ok();
    if port.as_deref() == Some("0") {
        assert!(build_core(&opts).await.is_err());
        return;
    }
    let case = std::env::var("H06_CASE").unwrap();
    if case == "bad-script" {
        let error = build_core(&opts).await.err().unwrap().to_string();
        assert!(
            error.contains("mock.toml") && error.contains("repeet"),
            "{error}"
        );
        return;
    }
    let core = build_core(&opts).await.unwrap();
    assert_eq!(core.config().memory.embedder, MemoryEmbedder::Off);
    let provider = if port.is_some() { "pgo" } else { "mock" };
    assert_eq!(core.providers().ids(), [provider]);
    let server = start_test_daemon(&socket, paths.clone(), config, core.clone()).await;
    let (mut writer, mut lines) = connect_client(&socket).await;
    let cwd = paths.config_file().parent().unwrap().to_owned();
    let session = attach_new(&mut writer, &mut lines, 2, &cwd).await;
    // Change the file under the watcher. Wait for a real reload, not a debounce delay.
    let mut text = std::fs::read_to_string(paths.config_file()).unwrap_or_default();
    text = text.replace("embedder = \"provider\"", "embedder = \"local\"");
    text.push_str("\n[daemon]\nidle_timeout_secs = 8765\n");
    std::fs::write(paths.config_file(), text).unwrap();
    while core.config().daemon.idle_timeout_secs != 8765 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let (mut gui, mut events) = connect_client(&socket).await;
    let attached = request(
        &mut gui,
        &mut events,
        2,
        Request::Attach(Attach::Latest { cwd: cwd.clone() }),
    )
    .await;
    assert!(matches!(attached, Reply::Attached(snapshot) if snapshot.meta.id == session));
    assert_eq!(core.providers().ids(), [provider]);
    let memory = |op| Request::Memory {
        op,
        cwd: cwd.clone(),
    };
    assert!(matches!(
        request(&mut gui, &mut events, 16, memory(MemoryOp::Status)).await,
        Reply::MemoryStatus(s) if s.embedder == MemoryEmbedder::Off && s.active_embedder.is_none()
    ));
    if opts.config.sandbox.mode == SandboxMode::Strict {
        assert!(matches!(
            request(&mut gui, &mut events, 17, Request::SandboxStatus).await,
            Reply::SandboxStatus(s) if s.network == NetworkPolicy::Blocked
        ));
    }
    // Shared app post-attach actions and the GUI onboarding requests.
    for (id, req) in [
        Request::Subscribe {
            agents: vec![],
            all: true,
        },
        Request::ListPlugins,
        Request::ListSkills,
        Request::ListMcpServers,
        Request::ListSessions {
            limit: 50,
            cwd: None,
            before: None,
        },
        Request::ListModels,
        Request::UpdateStatus,
        Request::ListAuth,
        Request::RefreshModels,
        Request::GitLog { after: None },
    ]
    .into_iter()
    .enumerate()
    {
        let reply = request(&mut gui, &mut events, id as u64 + 3, req).await;
        assert!(!matches!(reply, Reply::Error { .. }), "{reply:?}");
    }
    for req in [
        memory(MemoryOp::Download { model: None }),
        memory(MemoryOp::Reindex),
        Request::UpdateCheck,
        Request::NetworkRetest,
        Request::BrowseMarketplace {
            source: format!("https://{trap}/marketplace.json"),
            query: String::new(),
        },
    ] {
        assert!(matches!(
            request(&mut gui, &mut events, 20, req).await,
            Reply::Error { .. }
        ));
    }
    let project = paths.config_file().parent().unwrap().to_owned();
    std::fs::write(project.join("README.md"), "# Demo\nDraft\n").unwrap();
    let store = pled_harness_daemon::wiring::shared_store(&paths.db_file()).unwrap();
    match case.as_str() {
        "gui" => {
            let Reply::Models { models } =
                request(&mut writer, &mut lines, 21, Request::ListModels).await
            else {
                panic!("expected catalog");
            };
            for (id, tier, window) in [
                ("lead", ModelTier::Frontier, 200_000),
                ("scout", ModelTier::Standard, 64_000),
            ] {
                let info = models.iter().find(|m| m.route.model == id).unwrap();
                assert_eq!((info.tier, info.context_window), (Some(tier), Some(window)));
            }
            assert!(models.iter().any(|m| m.route.model == "fusion"));
            let mode = Request::SetMode { mode: Mode::Auto };
            assert_eq!(request(&mut writer, &mut lines, 22, mode).await, Reply::Ok);
            let first = prompt(&mut writer, &mut lines, 23).await;
            assert!(
                first.reasoning && first.text.contains("(README.md)"),
                "{first:?}"
            );
            let tools = prompt(&mut writer, &mut lines, 24).await;
            assert!(tools.text.contains("Updated"), "{tools:?}");
            assert_eq!(
                std::fs::read_to_string(project.join("README.md")).unwrap(),
                "# Demo\nReady\n"
            );
            let rows = store
                .load_messages(&session, &AgentId::main())
                .await
                .unwrap();
            let results: Vec<_> = rows
                .iter()
                .flat_map(|row| &row.message.content)
                .filter_map(|block| {
                    if let ContentBlock::ToolResult {
                        is_error, content, ..
                    } = block
                    {
                        assert!(!is_error, "{content}");
                        Some(content)
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(results.len(), 3);
            assert!(
                results[0].contains("Draft") && results[2].contains("Ready"),
                "{results:?}"
            );
            let retry = prompt(&mut writer, &mut lines, 25).await;
            assert!(retry.retry && retry.text.contains("Recovered"), "{retry:?}");
            let failure = prompt(&mut writer, &mut lines, 26).await;
            assert!(
                matches!(failure.stop, Some(TurnStop::Failed { message }) if message.contains("offline failure"))
            );
            let fusion = Request::SetFusion {
                fusion: Some(Default::default()),
            };
            assert_eq!(
                request(&mut writer, &mut lines, 27, fusion).await,
                Reply::Ok
            );
            let pick = core.session(&session).unwrap().meta().fusion.unwrap();
            assert_eq!(pick.lead, ModelRoute::new("mock", "lead"));
            assert_eq!(pick.sidekick, ModelRoute::new("mock", "scout"));
            let subscribe = Request::Subscribe {
                agents: vec![],
                all: true,
            };
            assert_eq!(
                request(&mut writer, &mut lines, 28, subscribe).await,
                Reply::Ok
            );
            let delegated = prompt(&mut writer, &mut lines, 29).await;
            assert!(delegated.text.contains("Delegated"), "{delegated:?}");
            let mut report = String::new();
            loop {
                match read_msg(&mut lines).await {
                    ServerMessage::Event {
                        event: Event::TextDelta { agent, text, .. },
                        ..
                    } if !agent.is_main() => report.push_str(&text),
                    ServerMessage::Event {
                        event: Event::TurnEnded { agent, stop, .. },
                        ..
                    } if agent.is_main() => {
                        assert_eq!(stop, TurnStop::Completed);
                        break;
                    }
                    _ => {}
                }
            }
            assert!(report.contains("RESULT: done"), "{report}");
        }
        "odd" | "even" => {
            let (turns, count) = if case == "odd" { (11, 25) } else { (10, 26) };
            for i in 0..turns {
                let reply = prompt(&mut writer, &mut lines, 21 + i).await;
                assert_eq!(reply.stop, Some(TurnStop::Completed), "{reply:?}");
            }
            let rows = store
                .load_messages(&session, &AgentId::main())
                .await
                .unwrap();
            assert_eq!(rows.len(), count);
            assert!(rows.iter().any(|row| row.message.content.iter().any(|block|
                matches!(block, ContentBlock::ToolResult { is_error: false, content, .. } if content.contains("Draft"))
            )));
            assert!(matches!(
                prompt(&mut writer, &mut lines, 40).await.stop,
                Some(TurnStop::Failed { .. })
            ));
        }
        _ => {
            let reply = prompt(&mut writer, &mut lines, 21).await;
            assert_eq!(
                reply.text,
                if port.is_some() {
                    "replayed"
                } else {
                    "Hello from the mock provider."
                }
            );
        }
    }
    assert!(pled_harness_telemetry::get().is_none());
    assert_eq!(
        request(
            &mut writer,
            &mut lines,
            50,
            Request::Shutdown { force: true }
        )
        .await,
        Reply::Ok
    );
    server.await.unwrap().unwrap();
}

#[derive(Debug, Default)]
struct Answer {
    text: String,
    reasoning: bool,
    retry: bool,
    stop: Option<TurnStop>,
}

async fn prompt(writer: &mut ClientWriter, lines: &mut ClientLines, id: u64) -> Answer {
    let req = Request::UserMessage {
        text: format!("Review {id}"),
        images: vec![],
        message_id: None,
        attachments: vec![],
    };
    send_env(writer, &Envelope { id, req }).await;
    let mut answer = Answer::default();
    loop {
        match read_msg(lines).await {
            ServerMessage::Event { event, .. } => match event {
                Event::TextDelta { text, .. } => answer.text.push_str(&text),
                Event::ReasoningDelta { .. } => answer.reasoning = true,
                Event::ProviderWait {
                    wait: Some(ProviderWait::Retrying { .. }),
                    ..
                } => answer.retry = true,
                Event::TurnEnded { agent, stop, .. } if agent.is_main() => {
                    answer.stop = Some(stop);
                    return answer;
                }
                _ => {}
            },
            ServerMessage::Reply {
                id: reply_id,
                reply,
            } if reply_id == id => assert_eq!(reply, Reply::Ok),
            _ => {}
        }
    }
}
