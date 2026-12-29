//! A separate process for the daemon's process-wide telemetry instance.
use std::sync::Arc;
use std::time::Duration;

use pled_harness_config::Paths;
use pled_harness_core::{Core, CoreDeps};
use pled_harness_daemon::connection::{ServerControl, serve_connection, serve_remote};
use pled_harness_daemon::remote::RemoteDevice;
use pled_harness_ipc as ipc;
use pled_harness_plugin::marketplace::{HttpFetcher, Marketplace};
use pled_harness_provider::{MockProvider, ProviderRegistry};
use pled_harness_types::{
    Attach, ClientFrontend, ClientHello, ClientId, Envelope, Event, ModelRoute, PROTOCOL_VERSION,
    Reply, Request, ServerMessage, ToastLevel,
};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

async fn ask<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut BufReader<S>,
    id: u64,
    req: Request,
    forbidden: &str,
) -> Reply {
    let mut line = serde_json::to_string(&Envelope { id, req }).unwrap();
    line.push('\n');
    stream.write_all(line.as_bytes()).await.unwrap();
    loop {
        line.clear();
        let n = tokio::time::timeout(Duration::from_secs(5), stream.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        assert_ne!(n, 0);
        assert!(
            !line.contains(forbidden),
            "private report key on the remote wire"
        );
        if let ServerMessage::Reply { id: got, reply } = serde_json::from_str(&line).unwrap() {
            assert_eq!(got, id);
            return reply;
        }
    }
}

fn hello(frontend: ClientFrontend) -> Request {
    Request::Hello(ClientHello {
        client_id: ClientId::generate(),
        app_version: "test".into(),
        protocol: PROTOCOL_VERSION,
        frontend: Some(frontend),
    })
}

#[tokio::test]
async fn only_the_local_socket_gets_the_report_key() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::under(tmp.path());
    paths.ensure_dirs().unwrap();
    std::fs::write(paths.config_file(), "[telemetry]\nenabled = true\nheartbeat = false\nurl = 'http://127.0.0.1:9'\n[update]\ncheck = false\n").unwrap();
    let config = pled_harness_config::load(&paths).unwrap();
    let telemetry = pled_harness_telemetry::start(
        paths.state_dir.clone(),
        "test",
        &config.telemetry,
        Some("none"),
    );
    let mut providers = ProviderRegistry::offline();
    providers.insert(Arc::new(MockProvider::new("mock")));
    providers.set_default_route(Some(ModelRoute::new("mock", "mock-model")));
    let store = pled_harness_store::Store::open(&paths.db_file()).unwrap();
    let core = Core::new(CoreDeps {
        marketplace: Arc::new(Marketplace::new(
            Arc::new(HttpFetcher::new()),
            paths.cache_dir.join("marketplace"),
            paths.cache_dir.join("plugins"),
            pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
        )),
        paths: paths.clone(),
        config: Arc::new(config),
        providers: Arc::new(providers),
        tools: pled_harness_tools::builtin_tools(&Default::default()),
        tasks: pled_harness_exec::TaskManager::new(paths.spool_dir(), Default::default()),
        mcp: pled_harness_mcp::McpPool::new(Default::default(), None, None),
        plugins: Arc::default(),
        store: store.clone(),
        app_version: "test".into(),
        skills: Arc::default(),
    })
    .await;
    let control = ServerControl {
        shutdown: Default::default(),
        graceful_shutdown: Default::default(),
        connections: Arc::default(),
        app_version: "test".into(),
        pid: 1,
        host_name: Some("test-host".into()),
        paths: paths.clone(),
        disconnected: Arc::default(),
        attach_store: store,
        remote: Default::default(),
        config_stamp: Default::default(),
    };
    let endpoint = ipc::Endpoint::new(paths.socket_path());
    let listener = ipc::bind(&endpoint).unwrap();
    let (client, socket) = tokio::join!(ipc::connect(&endpoint), listener.accept());
    let mut local = BufReader::new(client.unwrap());
    let local_task = tokio::spawn(serve_connection(
        socket.unwrap(),
        core.clone(),
        control.clone(),
    ));
    let (client, stream) = tokio::io::duplex(64 * 1024);
    let mut remote = BufReader::new(client);
    let device = RemoteDevice {
        id: "private-device-id".into(),
        name: "phone".into(),
    };
    let remote_task = tokio::spawn(serve_remote(stream, core.clone(), control.clone(), device));

    assert!(matches!(
        ask(&mut local, 1, hello(ClientFrontend::Gui), "\0").await,
        Reply::Hello { .. }
    ));
    let Reply::TelemetryStatus(status) = ask(&mut local, 2, Request::TelemetryStatus, "\0").await
    else {
        panic!("missing local status")
    };
    let id = status.id.unwrap();
    assert_eq!(
        status.page_url.unwrap(),
        format!("http://127.0.0.1:9/telemetry/{id}")
    );
    // Seed a local session in tmp.path() first so the remote client attaches
    // within an existing workspace (C1 confinement).
    let local_attach = Attach::New {
        cwd: tmp.path().to_owned(),
        model: Some(ModelRoute::new("mock", "mock-model")),
        effort: None,
        mode: None,
        profile: None,
        max_turns: None,
        max_budget_usd: None,
    };
    assert!(matches!(
        ask(&mut local, 3, Request::Attach(local_attach), "\0").await,
        Reply::Attached(_)
    ));
    assert!(matches!(
        ask(&mut remote, 1, hello(ClientFrontend::Acp), &id).await,
        Reply::Hello { .. }
    ));
    for i in [2, 5] {
        let Reply::TelemetryStatus(status) =
            ask(&mut remote, i, Request::TelemetryStatus, &id).await
        else {
            panic!("missing remote status")
        };
        assert!(status.enabled && status.id.is_none() && status.page_url.is_none());
        if i == 2 {
            let attach = Attach::New {
                cwd: tmp.path().to_owned(),
                model: Some(ModelRoute::new("mock", "mock-model")),
                effort: None,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            };
            assert!(matches!(
                ask(&mut remote, 3, Request::Attach(attach), &id).await,
                Reply::Attached(_)
            ));
            assert!(matches!(
                ask(&mut remote, 4, Request::GetSnapshot, &id).await,
                Reply::Snapshot(_)
            ));
        }
    }
    for (i, request) in [
        Request::TelemetryNewId,
        Request::TelemetryDeleteData,
        Request::TelemetrySetEnabled { enabled: false },
    ]
    .into_iter()
    .enumerate()
    {
        assert!(matches!(
            ask(&mut remote, 6 + i as u64, request, &id).await,
            Reply::Error { .. }
        ));
    }
    let Reply::TelemetryStatus(rotated) = ask(&mut local, 3, Request::TelemetryNewId, "\0").await
    else {
        panic!("missing new id")
    };
    let new_id = rotated.id.unwrap();
    assert_ne!(id, new_id);
    core.broadcast_event(Event::Toast {
        level: ToastLevel::Info,
        title: "barrier".into(),
        detail: None,
    });
    loop {
        let mut line = String::new();
        let n = tokio::time::timeout(Duration::from_secs(5), remote.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        assert_ne!(n, 0);
        assert!(!line.contains(&id) && !line.contains(&new_id));
        if line.contains("barrier") {
            break;
        }
    }
    telemetry.flush();
    let state: serde_json::Value = pled_harness_telemetry::files::read_json(
        &pled_harness_telemetry::files::Files::in_dir(&paths.state_dir).state,
    )
    .unwrap();
    assert_eq!(
        state["counters"]["frontends"],
        serde_json::json!(["gui", "remote"])
    );
    control.shutdown.cancel();
    local_task.await.unwrap();
    remote_task.await.unwrap();
}
