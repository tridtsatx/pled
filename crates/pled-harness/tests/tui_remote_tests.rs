//! `pled --remote` without a GUI: the TUI's connection path against a real
//! `pled serve` through an in-process relay. `pled_harness_remote_client::hosts` is
//! exactly what `TuiOptions.remote` dials (`RemoteHost::pair` / `connect`), so this
//! covers pair, connect, a turn and reconnect with no terminal at all.

#![cfg(unix)]

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use pled_harness_client::{ClientEvent, ClientOptions, EventReceiver};
use pled_harness_config::Paths;
use pled_harness_relay::testing::TestRelay;
use pled_harness_remote_client::hosts;
use pled_harness_types::{Attach, Event, RemoteLinkState, Reply, Request, TurnStop};
use tokio::process::Command;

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

/// Reads events until `matches` accepts one.
async fn until<T>(
    events: &mut EventReceiver,
    mut matches: impl FnMut(ClientEvent) -> Option<T>,
) -> T {
    tokio::time::timeout(WAIT, async {
        loop {
            let event = events.recv().await.expect("the event stream ended");
            if let Some(found) = matches(event) {
                return found;
            }
        }
    })
    .await
    .expect("timed out waiting for an event")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tui_remote_path_pairs_connects_and_reconnects() {
    let mut relay = TestRelay::start().await.unwrap();
    let host_home = tempfile::tempdir().unwrap();
    let desktop_home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    std::fs::write(
        host_home.path().join("config.toml"),
        format!(
            "[remote]\nenabled = true\nrelay_url = \"{}\"\n",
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

    // The host's own client: wait for the relay link, then take a pairing offer.
    let mut host_opts = ClientOptions::new(Paths::under(host_home.path()), "test");
    host_opts.socket = Some(socket.clone());
    host_opts.spawn_daemon = false;
    let (host_client, _host_events) = pled_harness_client::Client::connect(host_opts)
        .await
        .unwrap();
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

    // The TUI's host choice (`pled --remote` with nothing paired: the default) and its
    // pairing, exactly what `remote_ui::remote_start` runs.
    let local = Paths::under(desktop_home.path());
    let host = hosts::choose(&local, None).unwrap();
    assert_eq!(host.name(), hosts::DEFAULT_NAME);
    assert!(!host.is_paired().unwrap());
    let (client, mut events) = host
        .pair(&offer.code, &hosts::default_device_name(), "test")
        .await
        .unwrap();
    assert!(host.is_paired().unwrap());
    until(&mut events, |event| {
        matches!(event, ClientEvent::Connected { .. }).then_some(())
    })
    .await;

    // A turn with the mock provider, over the relay.
    let snapshot = client
        .attach(Attach::New {
            cwd: project.path().to_path_buf(),
            model: None,
            effort: None,
            mode: None,
        })
        .await
        .unwrap();
    let session = snapshot.meta.id;
    let reply = client
        .request(Request::UserMessage {
            text: "hello from the terminal".into(),
            images: Vec::new(),
            message_id: None,
            attachments: Vec::new(),
        })
        .await
        .unwrap();
    assert!(matches!(reply, Reply::Ok), "{reply:?}");
    let stop = until(&mut events, |event| match event {
        ClientEvent::Event {
            event: Event::TurnEnded { stop, .. },
            ..
        } => Some(stop),
        _ => None,
    })
    .await;
    assert!(matches!(stop, TurnStop::Completed), "{stop:?}");

    // The relay restarts: the link drops and the client re-dials with the saved identity.
    relay.restart().await.unwrap();
    until(&mut events, |event| {
        matches!(event, ClientEvent::Disconnected { .. }).then_some(())
    })
    .await;
    until(&mut events, |event| {
        matches!(event, ClientEvent::Connected { .. }).then_some(())
    })
    .await;
    assert_eq!(client.session().as_ref(), Some(&session));

    // A fresh start from the saved identity, as the next `pled --remote` does.
    let (resumed, mut resumed_events) = host.connect("test").await.unwrap();
    until(&mut resumed_events, |event| {
        matches!(event, ClientEvent::Connected { .. }).then_some(())
    })
    .await;
    assert_eq!(resumed.list_sessions(20, None).await.unwrap().len(), 1);
    resumed.close().await;
    client.close().await;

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
