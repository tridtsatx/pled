#![cfg(unix)]

//! Remote control end to end: the real `pled-relay` on 127.0.0.1, a real daemon (`run`)
//! with `remote.enabled`, and the device client pairing and speaking the daemon protocol
//! through Noise. The relay must only ever see ciphertext.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use pled_harness_core::{Core, CoreDeps};
use pled_harness_daemon::{DaemonOptions, run};
use pled_harness_exec::TaskManager;
use pled_harness_ipc::{self as ipc, Endpoint};
use pled_harness_mcp::McpPool;
use pled_harness_provider::ProviderRegistry;
use pled_harness_provider::mock::{MockProvider, MockResponse};
use pled_harness_relay::testing::TestRelay;
use pled_harness_remote::device;
use pled_harness_remote::pairing::PairingCode;
use pled_harness_tools::builtin_tools;
use pled_harness_types::protocol::{
    Attach, AttachEnvelope, ClientHello, Envelope, Event, PROTOCOL_VERSION, Reply, Request,
    ServerMessage,
};
use pled_harness_types::{
    ClientId, Config, ExecConfig, ModelRoute, RemoteLinkState, RemoteStatus, WebConfig,
};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, Lines};

const SECRET_PROMPT: &str = "SECRET-PROMPT-MARKER-4417";
const SECRET_REPLY: &str = "SECRET-REPLY-MARKER-9023";

struct Daemon {
    tmp: tempfile::TempDir,
    socket: std::path::PathBuf,
    pid_file: std::path::PathBuf,
    task: tokio::task::JoinHandle<Result<(), pled_harness_daemon::DaemonError>>,
}

async fn start_daemon(remote: Option<&str>) -> Daemon {
    start_daemon_idle(remote, 3600).await
}

async fn start_daemon_idle(remote: Option<&str>, idle_timeout_secs: u64) -> Daemon {
    let tmp = tempfile::tempdir().unwrap();
    let paths = pled_harness_config::Paths::under(tmp.path());
    let mut config = Config::default();
    config.daemon.idle_timeout_secs = idle_timeout_secs;
    config.providers.insert(
        "mock".to_string(),
        pled_harness_types::ProviderConfig::default(),
    );
    config.provider.default = Some("mock/mock-model".to_string());
    if let Some(url) = remote {
        config.remote.enabled = true;
        config.remote.relay_url = url.to_string();
    }
    let config = Arc::new(config);

    let mock = Arc::new(MockProvider::new("mock"));
    mock.push(MockResponse::Text(SECRET_REPLY.to_string()));
    let store = pled_harness_daemon::wiring::shared_store(&paths.db_file()).unwrap();
    let mut providers = ProviderRegistry::empty();
    providers.insert(mock);
    providers.set_default_route(Some(ModelRoute::new("mock", "mock-model")));
    let marketplace = Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
        Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
        paths.cache_dir.join("marketplace"),
        paths.cache_dir.join("plugins"),
        pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
    ));
    let core = Core::new(CoreDeps {
        marketplace,
        config: Arc::clone(&config),
        paths: paths.clone(),
        providers: Arc::new(providers),
        tools: builtin_tools(&WebConfig::default()),
        tasks: TaskManager::new(tmp.path().to_path_buf(), ExecConfig::default()),
        mcp: McpPool::new(BTreeMap::new(), None, None),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store,
        app_version: "0.1.0".to_string(),
        skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
    })
    .await;

    let socket = tmp.path().join("d.sock");
    let pid_file = paths.pid_file();
    let task = tokio::spawn(run(
        DaemonOptions {
            paths,
            config,
            socket: socket.clone(),
            app_version: "0.1.0".to_string(),
        },
        core,
    ));
    Daemon {
        tmp,
        socket,
        pid_file,
        task,
    }
}

async fn send<W: AsyncWrite + Unpin>(writer: &mut W, id: u64, req: Request) {
    let mut line = serde_json::to_string(&Envelope { id, req }).unwrap();
    line.push('\n');
    writer.write_all(line.as_bytes()).await.unwrap();
    writer.flush().await.unwrap();
}

async fn next<R: AsyncRead + Unpin>(lines: &mut Lines<BufReader<R>>) -> ServerMessage {
    let line = tokio::time::timeout(Duration::from_secs(15), lines.next_line())
        .await
        .expect("timed out waiting for the daemon")
        .unwrap()
        .expect("the daemon closed the stream");
    serde_json::from_str(&line).unwrap()
}

async fn reply<R: AsyncRead + Unpin>(lines: &mut Lines<BufReader<R>>, id: u64) -> Reply {
    loop {
        if let ServerMessage::Reply { id: got, reply } = next(lines).await
            && got == id
        {
            return reply;
        }
    }
}

async fn hello<W: AsyncWrite + Unpin, R: AsyncRead + Unpin>(
    writer: &mut W,
    lines: &mut Lines<BufReader<R>>,
) {
    send(
        writer,
        1,
        Request::Hello(ClientHello {
            client_id: ClientId::generate(),
            app_version: "0.1.0".into(),
            protocol: PROTOCOL_VERSION,
            frontend: None,
        }),
    )
    .await;
    assert!(matches!(reply(lines, 1).await, Reply::Hello { .. }));
}

async fn local(
    daemon: &Daemon,
) -> (
    pled_harness_ipc::WriteHalf,
    Lines<BufReader<pled_harness_ipc::ReadHalf>>,
) {
    // The socket path can appear before listen(); the PID file cannot.
    tokio::time::timeout(Duration::from_secs(4), async {
        while !daemon.pid_file.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("daemon did not bind");
    let stream = ipc::connect(&Endpoint::new(&daemon.socket)).await.unwrap();
    let (reader, mut writer) = stream.into_split();
    let mut lines = BufReader::new(reader).lines();
    hello(&mut writer, &mut lines).await;
    (writer, lines)
}

async fn status<W: AsyncWrite + Unpin, R: AsyncRead + Unpin>(
    writer: &mut W,
    lines: &mut Lines<BufReader<R>>,
    id: u64,
) -> RemoteStatus {
    send(writer, id, Request::RemoteStatus).await;
    match reply(lines, id).await {
        Reply::RemoteStatus(status) => *status,
        other => panic!("expected RemoteStatus, got {other:?}"),
    }
}

/// Polls the daemon's status until the relay link is up.
async fn wait_connected<W: AsyncWrite + Unpin, R: AsyncRead + Unpin>(
    writer: &mut W,
    lines: &mut Lines<BufReader<R>>,
) {
    for id in 100..400 {
        if status(writer, lines, id).await.link == RemoteLinkState::Connected {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the daemon never joined the relay");
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paired_device_lists_sessions_and_streams_events_and_the_relay_sees_only_ciphertext() {
    let relay = TestRelay::start().await.unwrap();
    let daemon = start_daemon(Some(&relay.url())).await;
    let (mut lw, mut ll) = local(&daemon).await;
    wait_connected(&mut lw, &mut ll).await;

    // Seed a local session in daemon.tmp.path() before pairing so the remote client
    // may open a session inside an existing workspace (C1 confinement), and without
    // consuming the pairing Event::RemoteStatus that arrives on `ll` below.
    send(
        &mut lw,
        3,
        Request::Attach(Attach::New {
            cwd: daemon.tmp.path().to_path_buf(),
            model: None,
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        }),
    )
    .await;
    assert!(matches!(reply(&mut ll, 3).await, Reply::Attached(_)));

    // Pair from the daemon's own offer, like the GUI's QR code.
    send(&mut lw, 2, Request::RemoteStartPairing).await;
    let Reply::RemotePairing(offer) = reply(&mut ll, 2).await else {
        panic!("expected a pairing offer");
    };
    assert!(offer.code.starts_with("pled://pair/1/"));
    let code = PairingCode::parse(&offer.code).unwrap();
    let (identity, link) = device::pair(&code, "Test phone", now()).await.unwrap();
    let _ = identity;

    // The device speaks the daemon's ordinary protocol.
    let (reader, mut writer) = tokio::io::split(link.stream);
    let mut lines = BufReader::new(reader).lines();
    hello(&mut writer, &mut lines).await;

    send(
        &mut writer,
        2,
        Request::ListSessions {
            limit: 20,
            cwd: None,
            before: None,
        },
    )
    .await;
    assert!(matches!(reply(&mut lines, 2).await, Reply::Sessions { .. }));

    // Remote clients may not open a session at `/`.
    let root_attach = AttachEnvelope::new(
        20,
        Attach::New {
            cwd: std::path::PathBuf::from("/"),
            model: None,
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        },
        "remote-root-denied",
    );
    let mut root_line = serde_json::to_string(&root_attach).unwrap();
    root_line.push('\n');
    writer.write_all(root_line.as_bytes()).await.unwrap();
    writer.flush().await.unwrap();
    assert!(matches!(reply(&mut lines, 20).await, Reply::Error { .. }));

    // A session, a prompt, and the streamed events.
    let attach = AttachEnvelope::new(
        3,
        Attach::New {
            cwd: daemon.tmp.path().to_path_buf(),
            model: None,
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        },
        "remote-new",
    );
    let mut line = serde_json::to_string(&attach).unwrap();
    line.push('\n');
    writer.write_all(line.as_bytes()).await.unwrap();
    writer.flush().await.unwrap();
    assert!(matches!(reply(&mut lines, 3).await, Reply::Attached(_)));
    send(
        &mut writer,
        4,
        Request::UserMessage {
            text: SECRET_PROMPT.to_string(),
            images: Vec::new(),
            message_id: None,
            attachments: Vec::new(),
            files: Vec::new(),
        },
    )
    .await;
    // The event forwarder can beat the request reply to the wire.
    let mut accepted = false;
    let mut streamed = String::new();
    let mut ended = false;
    while !accepted || !ended {
        match next(&mut lines).await {
            ServerMessage::Reply { id: 4, reply } => {
                assert_eq!(reply, Reply::Ok);
                accepted = true;
            }
            ServerMessage::Event {
                event: Event::TextDelta { text, .. },
                ..
            } => streamed.push_str(&text),
            ServerMessage::Event {
                event: Event::TurnEnded { .. },
                ..
            } => {
                assert!(streamed.contains(SECRET_REPLY), "{streamed:?}");
                ended = true;
            }
            _ => {}
        }
    }

    // A paired phone does not manage pairing and cannot stop the daemon.
    send(&mut writer, 5, Request::RemoteStartPairing).await;
    assert!(matches!(reply(&mut lines, 5).await, Reply::Error { .. }));
    send(&mut writer, 6, Request::Shutdown { force: true }).await;
    assert!(matches!(reply(&mut lines, 6).await, Reply::Error { .. }));
    // Nor delete files on the machine; reading what Pled Harness occupies is fine.
    send(&mut writer, 50, Request::DiskClearCache).await;
    assert!(matches!(reply(&mut lines, 50).await, Reply::Error { .. }));
    send(&mut writer, 51, Request::DiskDeleteOldLogs).await;
    assert!(matches!(reply(&mut lines, 51).await, Reply::Error { .. }));
    send(&mut writer, 52, Request::DiskUsage).await;
    assert!(matches!(reply(&mut lines, 52).await, Reply::DiskUsage(_)));
    let from_phone = status(&mut writer, &mut lines, 7).await;
    assert_eq!(from_phone.devices.len(), 1);
    assert!(from_phone.devices[0].connected);

    // The local GUI saw the device arrive as an event.
    let mut announced = false;
    while !announced {
        if let ServerMessage::Event {
            event: Event::RemoteStatus(status),
            ..
        } = next(&mut ll).await
        {
            announced = status
                .devices
                .iter()
                .any(|d| d.name == "Test phone" && d.connected);
        }
    }

    // Revoking from the machine ends the phone's connection at once.
    let id = from_phone.devices[0].id.clone();
    send(&mut lw, 8, Request::RemoteRevokeDevice { device: id }).await;
    match reply(&mut ll, 8).await {
        Reply::RemoteStatus(status) => assert!(status.devices.is_empty()),
        other => panic!("expected RemoteStatus, got {other:?}"),
    }
    let ended = tokio::time::timeout(Duration::from_secs(10), async {
        while let Ok(Some(_)) = lines.next_line().await {}
    })
    .await;
    assert!(ended.is_ok(), "the revoked session stayed open");

    // Nothing the relay forwarded contains what was said.
    let seen = relay.seen_bytes();
    assert!(relay.frames() > 8);
    for marker in [SECRET_PROMPT, SECRET_REPLY, "list_sessions", "user_message"] {
        assert!(
            !contains(&seen, marker.as_bytes()),
            "{marker} reached the relay"
        );
    }

    send(&mut lw, 9, Request::Shutdown { force: true }).await;
    let _ = reply(&mut ll, 9).await;
    tokio::time::timeout(Duration::from_secs(15), daemon.task)
        .await
        .expect("the daemon did not stop")
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_control_is_off_unless_enabled() {
    let relay = TestRelay::start().await.unwrap();
    let daemon = start_daemon(None).await;
    let (mut writer, mut lines) = local(&daemon).await;
    let status = status(&mut writer, &mut lines, 2).await;
    assert!(!status.enabled);
    assert_eq!(status.link, RemoteLinkState::Off);
    send(&mut writer, 3, Request::RemoteStartPairing).await;
    assert!(matches!(reply(&mut lines, 3).await, Reply::Error { .. }));
    assert!(!relay.has_host());
    send(&mut writer, 4, Request::Shutdown { force: true }).await;
    let _ = reply(&mut lines, 4).await;
    daemon.task.await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn editing_the_config_file_turns_the_link_on_and_off() {
    let relay = TestRelay::start().await.unwrap();
    let daemon = start_daemon(None).await;
    let (mut writer, mut lines) = local(&daemon).await;
    let config = daemon.tmp.path().join("config.toml");

    std::fs::write(
        &config,
        format!(
            "[remote]\nenabled = true\nrelay_url = \"{}\"\n",
            relay.url()
        ),
    )
    .unwrap();
    wait_connected(&mut writer, &mut lines).await;
    assert!(relay.has_host());

    std::fs::write(&config, "[remote]\nenabled = false\n").unwrap();
    for id in 100..400 {
        if status(&mut writer, &mut lines, id).await.link == RemoteLinkState::Off {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        status(&mut writer, &mut lines, 500).await.link,
        RemoteLinkState::Off
    );

    send(&mut writer, 600, Request::Shutdown { force: true }).await;
    let _ = reply(&mut lines, 600).await;
    daemon.task.await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_control_keeps_an_idle_daemon_up_and_without_it_the_daemon_exits() {
    // Without remote control a daemon nobody is attached to shuts down at its idle timeout.
    let plain = start_daemon_idle(None, 1).await;
    tokio::time::timeout(Duration::from_secs(10), plain.task)
        .await
        .expect("the idle daemon did not shut down")
        .expect("idle daemon task panicked")
        .expect("idle daemon failed");

    // With remote control on, the same idle timeout does not end it: a phone must still reach it.
    let relay = TestRelay::start().await.unwrap();
    let daemon = start_daemon_idle(Some(&relay.url()), 1).await;
    for _ in 0..200 {
        if relay.has_host() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(relay.has_host());
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert!(
        !daemon.task.is_finished(),
        "the daemon idle-shut-down with remote control on"
    );
    let (mut writer, mut lines) = local(&daemon).await;
    send(&mut writer, 9, Request::Shutdown { force: true }).await;
    let _ = reply(&mut lines, 9).await;
    daemon.task.await.unwrap().unwrap();
}
