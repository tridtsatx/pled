//! The device-side `pled_harness_client::Client` over a remote link: pair through
//! `pled-harness-remote` against a real `pled serve` and an in-process relay, run a
//! turn with the mock provider, lose the relay, and see the client come back by itself.

#![cfg(unix)]

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use pled_harness_client::{Client, ClientEvent, ClientOptions, EventReceiver};
use pled_harness_config::Paths;
use pled_harness_relay::testing::TestRelay;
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

async fn session_count(client: &Client) -> usize {
    client.list_sessions(20, None).await.unwrap().len()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_remote_client_runs_a_turn_and_reconnects_through_the_relay() {
    let mut relay = TestRelay::start().await.unwrap();
    let host_home = tempfile::tempdir().unwrap();
    let device_home = tempfile::tempdir().unwrap();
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

    // The host's own, local client: pairing offers and the final shutdown.
    let mut local_opts = ClientOptions::new(Paths::under(host_home.path()), "test");
    local_opts.socket = Some(socket.clone());
    local_opts.spawn_daemon = false;
    let (local, _local_events) = Client::connect(local_opts).await.unwrap();
    for _ in 0..400 {
        let Reply::RemoteStatus(status) = local.request(Request::RemoteStatus).await.unwrap()
        else {
            panic!("expected a remote status");
        };
        if status.link == RemoteLinkState::Connected {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let Reply::RemotePairing(offer) = local.request(Request::RemoteStartPairing).await.unwrap()
    else {
        panic!("expected a pairing offer");
    };

    // Pair through the helper: a connected client and the saved identity.
    let state_dir = device_home.path().join("state");
    assert!(!pled_harness_remote_client::is_paired(&state_dir).unwrap());
    let (client, mut events) =
        pled_harness_remote_client::pair(&state_dir, &offer.code, "Test phone", "test")
            .await
            .unwrap();
    assert!(pled_harness_remote_client::is_paired(&state_dir).unwrap());
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(pled_harness_remote_client::identity_path(&state_dir))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    until(&mut events, |event| {
        matches!(event, ClientEvent::Connected { .. }).then_some(())
    })
    .await;
    // Seed a local session in project.path() so the remote client is allowed to
    // open a session inside that existing workspace (C1 confinement).
    assert_eq!(session_count(&client).await, 0);
    local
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
    assert_eq!(session_count(&client).await, 1);

    // A turn with the mock provider, over the link.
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
    let reply = client
        .request(Request::UserMessage {
            text: "hello over the relay".into(),
            images: Vec::new(),
            message_id: None,
            attachments: Vec::new(),
            files: Vec::new(),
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
    assert_eq!(session_count(&client).await, 2);

    // The relay restarts: every link drops; the client re-dials through the connector,
    // resumes the saved identity and re-attaches its session.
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
    assert_eq!(session_count(&client).await, 2);

    // A fresh start from the saved identity (the app after a restart).
    let (resumed, mut resumed_events) = pled_harness_remote_client::connect(&state_dir, "test")
        .await
        .unwrap();
    until(&mut resumed_events, |event| {
        matches!(event, ClientEvent::Connected { .. }).then_some(())
    })
    .await;
    assert_eq!(session_count(&resumed).await, 2);
    resumed.close().await;
    client.close().await;

    let stop = local
        .request(Request::Shutdown { force: true })
        .await
        .unwrap();
    assert!(matches!(stop, Reply::Ok));
    tokio::time::timeout(Duration::from_secs(15), daemon.wait())
        .await
        .expect("the daemon did not exit")
        .unwrap();
}
