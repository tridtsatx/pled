//! `pled remote connect` against a real `pled serve` process through an in-process
//! relay: the whole remote-control path, binaries included.

#![cfg(unix)]

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use pled_harness_ipc::{self as ipc, Endpoint};
use pled_harness_relay::testing::TestRelay;
use pled_harness_types::{
    ClientHello, ClientId, Envelope, PROTOCOL_VERSION, RemoteLinkState, Reply, Request,
    ServerMessage,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

fn pled(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pled"));
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("PLED_HOME", home)
        .env("HOME", home)
        .kill_on_drop(true);
    command
}

async fn ask(
    writer: &mut pled_harness_ipc::WriteHalf,
    lines: &mut tokio::io::Lines<BufReader<pled_harness_ipc::ReadHalf>>,
    id: u64,
    req: Request,
) -> Reply {
    let mut line = serde_json::to_string(&Envelope { id, req }).unwrap();
    line.push('\n');
    writer.write_all(line.as_bytes()).await.unwrap();
    loop {
        let next = tokio::time::timeout(Duration::from_secs(15), lines.next_line())
            .await
            .expect("the daemon did not answer")
            .unwrap()
            .expect("the daemon closed the socket");
        if let ServerMessage::Reply { id: got, reply } = serde_json::from_str(&next).unwrap()
            && got == id
        {
            return reply;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_test_client_pairs_and_reconnects_through_the_relay_to_a_real_daemon() {
    let relay = TestRelay::start().await.unwrap();
    let host_home = tempfile::tempdir().unwrap();
    let device_home = tempfile::tempdir().unwrap();
    std::fs::write(
        device_home.path().join("config.toml"),
        "[ui]\nlanguage = 'en'\n",
    )
    .unwrap();
    std::fs::write(
        host_home.path().join("config.toml"),
        format!(
            "[remote]\nenabled = true\nrelay_url = \"{}\"\n",
            relay.url()
        ),
    )
    .unwrap();

    let socket = host_home.path().join("d.sock");
    // The mock provider keeps the daemon off the network (no catalog or promo fetches).
    let mut daemon = pled(host_home.path())
        .env("PLED_MOCK_PROVIDER", "1")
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

    let stream = ipc::connect(&Endpoint::new(&socket)).await.unwrap();
    let (reader, mut writer) = stream.into_split();
    let mut lines = BufReader::new(reader).lines();
    let hello = Request::Hello(ClientHello {
        client_id: ClientId::generate(),
        app_version: "test".into(),
        protocol: PROTOCOL_VERSION,
        frontend: None,
    });
    assert!(matches!(
        ask(&mut writer, &mut lines, 1, hello).await,
        Reply::Hello { .. }
    ));
    let mut id = 10;
    loop {
        id += 1;
        let Reply::RemoteStatus(status) =
            ask(&mut writer, &mut lines, id, Request::RemoteStatus).await
        else {
            panic!("expected a remote status");
        };
        if status.link == RemoteLinkState::Connected {
            break;
        }
        assert!(id < 400, "the daemon never joined the relay");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let Reply::RemotePairing(offer) =
        ask(&mut writer, &mut lines, 2, Request::RemoteStartPairing).await
    else {
        panic!("expected a pairing offer");
    };

    let identity = device_home.path().join("device.json");
    let paired = pled(device_home.path())
        .args([
            "remote",
            "connect",
            &offer.code,
            "--name",
            "CLI phone",
            "--identity",
        ])
        .arg(&identity)
        .output()
        .await
        .unwrap();
    let out = String::from_utf8_lossy(&paired.stdout);
    assert!(
        paired.status.success(),
        "{out}\n{}",
        String::from_utf8_lossy(&paired.stderr)
    );
    assert!(out.contains("paired as \"CLI phone\""), "{out}");
    assert!(out.contains("connected to Pled Harness"), "{out}");
    assert!(out.contains("session(s)"), "{out}");

    // The saved identity reconnects without a code.
    let again = pled(device_home.path())
        .args(["remote", "connect", "--identity"])
        .arg(&identity)
        .output()
        .await
        .unwrap();
    let out = String::from_utf8_lossy(&again.stdout);
    assert!(
        again.status.success(),
        "{out}\n{}",
        String::from_utf8_lossy(&again.stderr)
    );
    assert!(out.contains("connected to Pled Harness"), "{out}");

    // The same code does not pair twice.
    let reused = pled(device_home.path())
        .args(["remote", "connect", &offer.code, "--identity"])
        .arg(device_home.path().join("other.json"))
        .output()
        .await
        .unwrap();
    assert!(!reused.status.success());

    let seen = relay.seen_bytes();
    assert!(relay.frames() > 4, "the relay saw the session");
    assert!(!seen.windows(13).any(|w| w == b"list_sessions"));

    let stop = ask(
        &mut writer,
        &mut lines,
        3,
        Request::Shutdown { force: true },
    )
    .await;
    assert!(matches!(stop, Reply::Ok));
    tokio::time::timeout(Duration::from_secs(15), daemon.wait())
        .await
        .expect("the daemon did not exit")
        .unwrap();
}
