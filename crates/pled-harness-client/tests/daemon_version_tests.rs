#![cfg(unix)]

//! A daemon of an older build on connect (spec §1): replaced when idle, kept when
//! busy, never replaced when newer. Both daemons run in-process. The executable
//! spawned by the client echoes its arguments into a per-test FIFO.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use pled_harness_client::StopOutcome;
use pled_harness_client::daemon_ctl::stop_daemon;
use pled_harness_client::{Client, ClientError, ClientEvent, ClientOptions, DaemonOutcome};
use pled_harness_config::Paths;
use pled_harness_ipc::{self as ipc, Endpoint, Stream};
use pled_harness_types::{
    Envelope, PROTOCOL_VERSION, Reply, Request, RunningWork, RuntimeStatsReply, ServerMessage,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio_util::sync::CancellationToken;

const CLIENT_VERSION: &str = "1.0.0";

/// One scripted daemon build.
struct FakeDaemon {
    version: &'static str,
    protocol: u32,
    busy: bool,
    /// `Shutdown`/`ShutdownIfIdle` requests that were obeyed.
    stops: AtomicUsize,
    /// Requests seen after `Hello`, by wire name.
    seen: std::sync::Mutex<Vec<&'static str>>,
    stopped: CancellationToken,
    concurrent_stops: Option<tokio::sync::Barrier>,
    replaced: CancellationToken,
}

impl FakeDaemon {
    fn new(version: &'static str, protocol: u32, busy: bool) -> Arc<Self> {
        Arc::new(Self {
            version,
            protocol,
            busy,
            stops: AtomicUsize::new(0),
            seen: std::sync::Mutex::new(Vec::new()),
            stopped: CancellationToken::new(),
            concurrent_stops: None,
            replaced: CancellationToken::new(),
        })
    }

    fn seen(&self) -> Vec<&'static str> {
        self.seen.lock().unwrap().clone()
    }
}

fn busy_reply() -> Reply {
    Reply::Busy(RunningWork {
        sessions: 1,
        turns: 1,
        ..RunningWork::default()
    })
}

/// Serve `daemon` on `socket` until it is told to stop; then release the socket.
fn serve(socket: PathBuf, daemon: Arc<FakeDaemon>) -> tokio::task::JoinHandle<()> {
    let listener = ipc::bind(&Endpoint::new(&socket)).unwrap();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = daemon.stopped.cancelled() => break,
                accepted = listener.accept() => {
                    let Ok(stream) = accepted else { break };
                    tokio::spawn(serve_conn(stream, Arc::clone(&daemon)));
                }
            }
        }
        // Never leave a refused but still linked socket for the next daemon.
        std::fs::remove_file(&socket).unwrap();
        drop(listener);
    })
}

async fn serve_conn(stream: Stream, daemon: Arc<FakeDaemon>) {
    let (read_half, mut write_half) = stream.into_split();
    let mut lines = BufReader::new(read_half).lines();
    let mut hello_done = false;
    loop {
        let line = tokio::select! {
            _ = daemon.stopped.cancelled() => return,
            line = lines.next_line() => line,
        };
        let Ok(Some(line)) = line else { return };
        let env: Envelope = serde_json::from_str(&line).unwrap();
        let (reply, close) = match env.req {
            Request::Hello(hello) if hello.protocol != daemon.protocol => (
                // What a real daemon sends, from its own build.
                Reply::Error {
                    message: format!(
                        "protocol version mismatch: client protocol is {}, daemon requires {}",
                        hello.protocol, daemon.protocol
                    ),
                },
                true,
            ),
            Request::Hello(_) => {
                hello_done = true;
                (
                    Reply::Hello {
                        daemon_version: daemon.version.into(),
                        protocol: daemon.protocol,
                        pid: 4242,
                        host_name: None,
                    },
                    false,
                )
            }
            req => {
                assert!(hello_done, "request before Hello");
                daemon.seen.lock().unwrap().push(req.name());
                match req {
                    Request::ShutdownIfIdle if daemon.busy => (busy_reply(), false),
                    // Protocol 14+ defers a graceful stop; older daemons exit at once.
                    Request::Shutdown { force: false }
                        if daemon.busy && daemon.protocol >= PROTOCOL_VERSION =>
                    {
                        (busy_reply(), false)
                    }
                    Request::ShutdownIfIdle | Request::Shutdown { .. } => {
                        // Both probes reach the old build. Only one gets an ack;
                        // the other loses its connection after the replacement binds.
                        if let Some(gate) = &daemon.concurrent_stops
                            && !gate.wait().await.is_leader()
                        {
                            daemon.replaced.cancelled().await;
                            return;
                        }
                        daemon.stops.fetch_add(1, Ordering::SeqCst);
                        (Reply::Ok, true)
                    }
                    Request::RuntimeStats => {
                        let mut stats = RuntimeStatsReply::default();
                        stats.core.agents_running = usize::from(daemon.busy);
                        (
                            Reply::RuntimeStats {
                                stats: Box::new(stats),
                            },
                            false,
                        )
                    }
                    Request::Ping => (Reply::Pong, false),
                    other => panic!("unexpected request {other:?}"),
                }
            }
        };
        let stop = matches!(reply, Reply::Ok) && close;
        let mut out = serde_json::to_string(&ServerMessage::Reply { id: env.id, reply }).unwrap();
        out.push('\n');
        let _ = write_half.write_all(out.as_bytes()).await;
        let _ = write_half.flush().await;
        if stop {
            daemon.stopped.cancel();
        }
        if close {
            return;
        }
    }
}

/// Use the child's redirected stdout, not a shared executable or a polled marker.
fn current_daemon_on_spawn(
    socket: PathBuf,
    old: &FakeDaemon,
) -> (Arc<FakeDaemon>, tokio::task::JoinHandle<()>) {
    let log = Paths::under(socket.parent().unwrap()).daemon_log();
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&log)
            .status()
            .unwrap()
            .success()
    );
    let pipe = tokio::net::unix::pipe::OpenOptions::new();
    let reader = pipe.open_receiver(&log).unwrap();
    // Prevent EOF before the client opens its end of the pipe.
    let writer = pipe.open_sender(&log).unwrap();
    let current = FakeDaemon::new(CLIENT_VERSION, PROTOCOL_VERSION, false);
    let daemon = Arc::clone(&current);
    let replaced = old.replaced.clone();
    let task = tokio::spawn(async move {
        let mut line = String::new();
        let mut reader = BufReader::new(reader);
        reader.read_line(&mut line).await.unwrap();
        drop(writer);
        assert_eq!(line, format!("serve --socket {}\n", socket.display()));
        assert!(
            !socket.exists(),
            "spawned while the old daemon held the socket"
        );
        let server = serve(socket, daemon);
        replaced.cancel();
        server.await.unwrap();
    });
    (current, task)
}

fn options(dir: &Path, socket: &Path) -> ClientOptions {
    let mut opts = ClientOptions::new(Paths::under(dir), CLIENT_VERSION);
    opts.socket = Some(socket.to_path_buf());
    opts.exe = Some("/bin/echo".into());
    opts
}

async fn connected(events: &mut pled_harness_client::EventReceiver) -> ClientEvent {
    events
        .recv()
        .await
        .expect("event stream closed before Connected")
}

#[tokio::test(flavor = "multi_thread")]
async fn idle_older_daemon_of_the_same_protocol_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("d.sock");
    let old = FakeDaemon::new("0.9.0", PROTOCOL_VERSION, false);
    let old_task = serve(socket.clone(), Arc::clone(&old));
    let (current, current_task) = current_daemon_on_spawn(socket.clone(), &old);

    let (client, mut events) = Client::connect(options(dir.path(), &socket)).await.unwrap();
    match connected(&mut events).await {
        ClientEvent::Connected {
            daemon_version,
            version_change: Some(change),
            ..
        } => {
            assert_eq!(daemon_version, CLIENT_VERSION, "attached to the new daemon");
            assert_eq!(change.outcome, DaemonOutcome::Restarted);
            assert_eq!(change.daemon_version, "0.9.0");
            assert_eq!(change.daemon_protocol, PROTOCOL_VERSION);
            assert_eq!(change.client_version, CLIENT_VERSION);
        }
        other => panic!("expected Connected with a restart, got {other:?}"),
    }
    assert_eq!(old.seen(), vec!["shutdown_if_idle"]);
    assert_eq!(old.stops.load(Ordering::SeqCst), 1);
    assert!(matches!(
        client.request(Request::Ping).await,
        Ok(Reply::Pong)
    ));

    client.close().await;
    old_task.await.unwrap();
    current.stopped.cancel();
    current_task.await.unwrap();
}

/// A daemon of an older-but-≥14 protocol (N-1) refuses our `Hello` with its
/// mismatch error, then answers `ShutdownIfIdle` in its own protocol.
#[tokio::test(flavor = "multi_thread")]
async fn idle_daemon_of_an_older_protocol_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("d.sock");
    let old = FakeDaemon::new(CLIENT_VERSION, PROTOCOL_VERSION - 1, false);
    let old_task = serve(socket.clone(), Arc::clone(&old));
    let (current, current_task) = current_daemon_on_spawn(socket.clone(), &old);

    let (client, mut events) = Client::connect(options(dir.path(), &socket)).await.unwrap();
    match connected(&mut events).await {
        ClientEvent::Connected {
            version_change: Some(change),
            ..
        } => {
            assert_eq!(change.outcome, DaemonOutcome::Restarted);
            assert_eq!(change.daemon_protocol, PROTOCOL_VERSION - 1);
            assert_eq!(change.client_protocol, PROTOCOL_VERSION);
            assert_eq!(
                change.versions(),
                format!(
                    "{CLIENT_VERSION} → {CLIENT_VERSION} · protocol {} → {PROTOCOL_VERSION}",
                    PROTOCOL_VERSION - 1
                )
            );
        }
        other => panic!("expected Connected with a restart, got {other:?}"),
    }
    assert_eq!(old.seen(), vec!["shutdown_if_idle"]);

    client.close().await;
    old_task.await.unwrap();
    current.stopped.cancel();
    current_task.await.unwrap();
}

/// Pre-v14 daemons cannot answer `ShutdownIfIdle`, so they are asked
/// `RuntimeStats` in their own protocol and stopped with `Shutdown`.
#[tokio::test(flavor = "multi_thread")]
async fn idle_pre_14_daemon_is_replaced_via_runtime_stats_and_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("d.sock");
    let old = FakeDaemon::new(CLIENT_VERSION, 13, false);
    let old_task = serve(socket.clone(), Arc::clone(&old));
    let (current, current_task) = current_daemon_on_spawn(socket.clone(), &old);

    let (client, mut events) = Client::connect(options(dir.path(), &socket)).await.unwrap();
    match connected(&mut events).await {
        ClientEvent::Connected {
            version_change: Some(change),
            ..
        } => {
            assert_eq!(change.outcome, DaemonOutcome::Restarted);
            assert_eq!(change.daemon_protocol, 13);
            assert_eq!(change.client_protocol, PROTOCOL_VERSION);
        }
        other => panic!("expected Connected with a restart, got {other:?}"),
    }
    assert_eq!(old.seen(), vec!["runtime_stats", "shutdown"]);

    client.close().await;
    old_task.await.unwrap();
    current.stopped.cancel();
    current_task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn busy_older_daemon_of_the_same_protocol_is_kept_and_used() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("d.sock");
    let old = FakeDaemon::new("0.9.0", PROTOCOL_VERSION, true);
    let old_task = serve(socket.clone(), Arc::clone(&old));

    let (client, mut events) = Client::connect(options(dir.path(), &socket)).await.unwrap();
    match connected(&mut events).await {
        ClientEvent::Connected {
            daemon_version,
            version_change: Some(change),
            ..
        } => {
            assert_eq!(daemon_version, "0.9.0");
            assert_eq!(change.outcome, DaemonOutcome::KeptBusy);
            assert!(change.to_string().contains("`pled daemon stop`"));
        }
        other => panic!("expected Connected with a kept daemon, got {other:?}"),
    }
    assert_eq!(old.stops.load(Ordering::SeqCst), 0);
    assert!(!Paths::under(dir.path()).daemon_log().exists());
    assert!(matches!(
        client.request(Request::Ping).await,
        Ok(Reply::Pong)
    ));

    client.close().await;
    old.stopped.cancel();
    old_task.await.unwrap();
}

/// An embedded panel may start a daemon but never replaces one it did not start.
#[tokio::test(flavor = "multi_thread")]
async fn idle_older_daemon_is_kept_when_replacing_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("d.sock");
    let old = FakeDaemon::new("0.9.0", PROTOCOL_VERSION, false);
    let old_task = serve(socket.clone(), Arc::clone(&old));

    let mut opts = options(dir.path(), &socket);
    opts.replace_outdated_daemon = false;
    let (client, mut events) = Client::connect(opts).await.unwrap();
    match connected(&mut events).await {
        ClientEvent::Connected {
            daemon_version,
            version_change: None,
            ..
        } => assert_eq!(daemon_version, "0.9.0"),
        other => panic!("expected Connected to the old daemon, got {other:?}"),
    }
    assert_eq!(old.stops.load(Ordering::SeqCst), 0);
    assert!(old.seen().iter().all(|call| *call != "shutdown_if_idle"));
    assert!(!Paths::under(dir.path()).daemon_log().exists());

    client.close().await;
    old.stopped.cancel();
    old_task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn busy_daemon_of_an_older_protocol_is_left_running_with_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("d.sock");
    let old = FakeDaemon::new(CLIENT_VERSION, PROTOCOL_VERSION - 1, true);
    let old_task = serve(socket.clone(), Arc::clone(&old));

    let error = Client::connect(options(dir.path(), &socket))
        .await
        .expect_err("an older protocol cannot be served");
    match &error {
        ClientError::OutdatedDaemonBusy(change) => {
            assert_eq!(change.outcome, DaemonOutcome::KeptBusy);
            assert_eq!(change.daemon_protocol, PROTOCOL_VERSION - 1);
        }
        other => panic!("expected OutdatedDaemonBusy, got {other:?}"),
    }
    assert!(error.to_string().contains("`pled daemon stop`"), "{error}");
    assert_eq!(old.seen(), vec!["shutdown_if_idle"]);
    assert_eq!(old.stops.load(Ordering::SeqCst), 0);

    old.stopped.cancel();
    old_task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn busy_pre_14_daemon_is_left_running_with_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("d.sock");
    let old = FakeDaemon::new(CLIENT_VERSION, 13, true);
    let old_task = serve(socket.clone(), Arc::clone(&old));

    let error = Client::connect(options(dir.path(), &socket))
        .await
        .expect_err("an older protocol cannot be served");
    match &error {
        ClientError::OutdatedDaemonBusy(change) => {
            assert_eq!(change.outcome, DaemonOutcome::KeptBusy);
            assert_eq!(change.daemon_protocol, 13);
        }
        other => panic!("expected OutdatedDaemonBusy, got {other:?}"),
    }
    assert!(error.to_string().contains("`pled daemon stop`"), "{error}");
    assert_eq!(old.seen(), vec!["runtime_stats"]);
    assert_eq!(old.stops.load(Ordering::SeqCst), 0);

    old.stopped.cancel();
    old_task.await.unwrap();
}

/// A newer daemon belongs to a newer client: never replaced from here.
#[tokio::test(flavor = "multi_thread")]
async fn newer_daemon_is_never_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("d.sock");
    let newer = FakeDaemon::new("2.0.0", PROTOCOL_VERSION, false);
    let task = serve(socket.clone(), Arc::clone(&newer));

    let (client, mut events) = Client::connect(options(dir.path(), &socket)).await.unwrap();
    assert!(matches!(
        connected(&mut events).await,
        ClientEvent::Connected {
            version_change: None,
            ..
        }
    ));
    assert!(newer.seen().is_empty());

    client.close().await;
    newer.stopped.cancel();
    task.await.unwrap();
}

/// `pled daemon stop` must reach a daemon of an older protocol too — the
/// busy notice tells the user to run it.
#[tokio::test(flavor = "multi_thread")]
async fn stop_daemon_speaks_the_daemons_protocol() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("d.sock");
    let old = FakeDaemon::new("0.9.0", PROTOCOL_VERSION - 1, true);
    let task = serve(socket.clone(), Arc::clone(&old));

    assert_eq!(
        stop_daemon(&socket, CLIENT_VERSION, false).await.unwrap(),
        StopOutcome::Stopped
    );
    assert_eq!(old.seen(), vec!["shutdown"]);
    task.await.unwrap();
}

/// A protocol 14+ daemon with running work defers a graceful stop and says so;
/// `pled daemon stop` must not claim it stopped.
#[tokio::test(flavor = "multi_thread")]
async fn stop_daemon_reports_a_deferred_exit() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("d.sock");
    let busy = FakeDaemon::new(CLIENT_VERSION, PROTOCOL_VERSION, true);
    let task = serve(socket.clone(), Arc::clone(&busy));

    assert_eq!(
        stop_daemon(&socket, CLIENT_VERSION, false).await.unwrap(),
        StopOutcome::Pending {
            work: RunningWork {
                sessions: 1,
                turns: 1,
                ..RunningWork::default()
            }
        }
    );
    assert_eq!(busy.stops.load(Ordering::SeqCst), 0);
    assert_eq!(
        stop_daemon(&socket, CLIENT_VERSION, true).await.unwrap(),
        StopOutcome::Stopped
    );
    task.await.unwrap();
}

/// Two clients of the new build start at once against one idle older daemon:
/// one replaces it, the other's probe hits a daemon that is going away. Neither
/// may fail or report a busy daemon; both end on this build's daemon.
#[tokio::test(flavor = "multi_thread")]
async fn concurrent_connects_both_end_on_the_new_daemon() {
    for protocol in [PROTOCOL_VERSION, PROTOCOL_VERSION - 1] {
        for round in 0..3 {
            let dir = tempfile::tempdir().unwrap();
            let socket = dir.path().join("d.sock");
            let mut old = FakeDaemon::new("0.9.0", protocol, false);
            Arc::get_mut(&mut old).unwrap().concurrent_stops = Some(tokio::sync::Barrier::new(2));
            let old_task = serve(socket.clone(), Arc::clone(&old));
            let (current, current_task) = current_daemon_on_spawn(socket.clone(), &old);

            let opts = options(dir.path(), &socket);
            let (a, b) = tokio::join!(Client::connect(opts.clone()), Client::connect(opts));
            let mut restarts = 0;
            for (name, result) in [("a", a), ("b", b)] {
                let (client, mut events) = result
                    .unwrap_or_else(|e| panic!("protocol {protocol} round {round}: {name}: {e}"));
                match connected(&mut events).await {
                    ClientEvent::Connected {
                        daemon_version,
                        version_change,
                        ..
                    } => {
                        assert_eq!(daemon_version, CLIENT_VERSION, "{name} on the old daemon");
                        match version_change.map(|change| change.outcome) {
                            Some(DaemonOutcome::Restarted) => restarts += 1,
                            None => {}
                            Some(DaemonOutcome::KeptBusy) => {
                                panic!("protocol {protocol} round {round}: {name}: false busy")
                            }
                        }
                    }
                    other => panic!("{name}: expected Connected, got {other:?}"),
                }
                client.close().await;
            }
            assert_eq!(restarts, 1, "exactly one client replaces the old daemon");
            old_task.await.unwrap();
            current.stopped.cancel();
            current_task.await.unwrap();
        }
    }
}
