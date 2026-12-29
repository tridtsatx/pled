//! The desktop GUI as a remote client: pair through what the connect dialog runs
//! (`RemoteHost::pair`), then let the GUI's daemon bridge dial the host through the
//! relay (what a `pled --remote` window does), run a turn with the mock provider in a session
//! on the host, lose the relay, and see the link come back by itself.

#![cfg(all(unix, feature = "gui"))]

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use pled_harness_client::{Client, ClientEvent, ClientOptions};
use pled_harness_config::Paths;
use pled_harness_gui::app::{BridgeMsg, DaemonBridge};
use pled_harness_relay::testing::TestRelay;
use pled_harness_types::{Attach, Event, RemoteLinkState, Reply, Request, TurnStop};
use tokio::process::Command;
use tokio::sync::mpsc;

const WAIT: Duration = Duration::from_secs(60);

fn pled(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pled"));
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("PLED_HOME", home)
        .env("HOME", home)
        // The mock provider keeps the daemon off the network and answers every turn.
        .env("PLED_MOCK_PROVIDER", "1")
        .kill_on_drop(true);
    command
}

/// Reads bridge messages until `matches` accepts one.
async fn until<T>(
    ui: &mut mpsc::Receiver<BridgeMsg>,
    mut matches: impl FnMut(BridgeMsg) -> Option<T>,
) -> T {
    tokio::time::timeout(WAIT, async {
        loop {
            let msg = ui.recv().await.expect("the bridge stopped");
            if let Some(found) = matches(msg) {
                return found;
            }
        }
    })
    .await
    .expect("timed out waiting for the bridge")
}

fn client_event(msg: BridgeMsg) -> Option<ClientEvent> {
    match msg {
        BridgeMsg::ClientEvent(event) => Some(event),
        BridgeMsg::ConnectFailed(reason) => panic!("the remote connect failed: {reason}"),
        BridgeMsg::Connected { .. } | BridgeMsg::Bg(_) | BridgeMsg::ResyncDue => None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_gui_pairs_and_drives_a_remote_daemon_through_the_relay() {
    let mut relay = TestRelay::start().await.unwrap();
    let host_home = tempfile::tempdir().unwrap();
    let desktop_home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let allowed = project
        .path()
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    std::fs::write(
        host_home.path().join("config.toml"),
        format!(
            "[remote]\nenabled = true\nrelay_url = \"{}\"\nallowed_roots = [\"{allowed}\"]\n",
            relay.url()
        ),
    )
    .unwrap();

    let socket = host_home.path().join("d.sock");
    let mut daemon = pled(host_home.path())
        .env("PLED_MOCK_RELAY", relay.url())
        .args(["serve", "--socket"])
        .arg(&socket)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..300 {
        if socket.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(socket.exists(), "the daemon did not start");

    // The host's own client: the pairing offer (what `pled remote pair` prints) and shutdown.
    let mut host_opts = ClientOptions::new(Paths::under(host_home.path()), "test");
    host_opts.socket = Some(socket.clone());
    host_opts.spawn_daemon = false;
    let (host_client, _host_events) = Client::connect(host_opts).await.unwrap();
    for _ in 0..400 {
        let Reply::RemoteStatus(status) = host_client.request(Request::RemoteStatus).await.unwrap()
        else {
            panic!("expected a remote status");
        };
        if status.link == RemoteLinkState::Connected {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let Reply::RemotePairing(offer) = host_client
        .request(Request::RemoteStartPairing)
        .await
        .unwrap()
    else {
        panic!("expected a pairing offer");
    };

    // The desktop: `pled --remote` with nothing paired means the default host; the dialog
    // pairs it, keeps the identity under the desktop's state dir, and lets go of the link.
    let desktop = Paths::under(desktop_home.path());
    let host = pled_harness_gui::remote::choose(&desktop, None).unwrap();
    assert!(!host.is_paired().unwrap());
    let (paired, events) = host
        .pair(&offer.code, "Test desktop", "test")
        .await
        .unwrap();
    drop(events);
    paired.close().await;
    assert!(host.is_paired().unwrap());
    assert_eq!(
        pled_harness_gui::remote::paired_names(&desktop).unwrap(),
        [host.name()]
    );
    assert!(host.dir().starts_with(&desktop.state_dir));
    // The next `pled --remote` picks the paired host by itself.
    assert_eq!(
        pled_harness_gui::remote::choose(&desktop, None).unwrap(),
        host
    );

    // The window's daemon bridge dials the host through the relay; nothing local is spawned.
    let mut opts = ClientOptions::new(desktop.clone(), "test");
    opts.spawn_daemon = false;
    let (_bg_tx, bg_rx) = mpsc::unbounded_channel();
    let (mut bridge, mut ui) = DaemonBridge::start(
        tokio::runtime::Handle::current(),
        opts,
        Some(host.clone()),
        bg_rx,
    );
    let client: Arc<Client> = until(&mut ui, |msg| match msg {
        BridgeMsg::Connected { client } => Some(client),
        BridgeMsg::ConnectFailed(reason) => panic!("the remote connect failed: {reason}"),
        BridgeMsg::ClientEvent(_) | BridgeMsg::Bg(_) | BridgeMsg::ResyncDue => None,
    })
    .await;
    assert!(
        !desktop.socket_path().exists(),
        "a remote window must not start a local daemon"
    );

    // What the window does first: the host's newest session (none yet), then a folder on the
    // host chosen in the picker.
    assert!(client.list_sessions(1, None).await.unwrap().is_empty());
    let snapshot = client
        .attach(Attach::New {
            cwd: project.path().to_path_buf(),
            model: None,
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .unwrap();
    let session = snapshot.meta.id;
    assert_eq!(snapshot.meta.cwd, project.path());
    let reply = client
        .request(Request::UserMessage {
            text: "hello from the desktop".into(),
            images: Vec::new(),
            message_id: None,
            attachments: Vec::new(),
            files: Vec::new(),
        })
        .await
        .unwrap();
    assert!(matches!(reply, Reply::Ok), "{reply:?}");
    let stop = until(&mut ui, |msg| match client_event(msg)? {
        ClientEvent::Event {
            event: Event::TurnEnded { stop, .. },
            ..
        } => Some(stop),
        _ => None,
    })
    .await;
    assert!(matches!(stop, TurnStop::Completed), "{stop:?}");
    let newest = client.list_sessions(1, None).await.unwrap();
    assert_eq!(newest.first().map(|meta| &meta.id), Some(&session));

    // The relay restarts: the link drops and the client re-dials with the saved identity.
    relay.restart().await.unwrap();
    until(&mut ui, |msg| match client_event(msg)? {
        ClientEvent::Disconnected { .. } => Some(()),
        _ => None,
    })
    .await;
    until(&mut ui, |msg| match client_event(msg)? {
        ClientEvent::Connected { .. } => Some(()),
        _ => None,
    })
    .await;
    assert_eq!(client.session().as_ref(), Some(&session));
    assert_eq!(client.list_sessions(20, None).await.unwrap().len(), 1);

    drop(client);
    tokio::task::spawn_blocking(move || bridge.shutdown())
        .await
        .unwrap();

    let stop = host_client
        .request(Request::Shutdown { force: true })
        .await
        .unwrap();
    assert!(matches!(stop, Reply::Ok));
    tokio::time::timeout(Duration::from_secs(15), daemon.wait())
        .await
        .expect("the daemon did not exit")
        .unwrap();
}
