#![cfg(unix)]

//! `pled remote pair|devices|revoke` against a real `pled serve` process through an
//! in-process relay, with `pled remote connect` as the phone: the headless pairing path,
//! binaries included. Remote control starts switched off, so the command has to turn it on.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use pled_harness_relay::testing::TestRelay;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

const WAIT: Duration = Duration::from_secs(60);

struct Fixture {
    relay: TestRelay,
    host_home: tempfile::TempDir,
    device_home: tempfile::TempDir,
    socket: PathBuf,
    daemon: Child,
}

fn pled(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pled"));
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("PLED_HOME", home)
        .env("HOME", home)
        // The mock provider keeps the daemon off the network (no catalog or promo fetches).
        .env("PLED_MOCK_PROVIDER", "1")
        .kill_on_drop(true);
    command
}

impl Fixture {
    async fn start() -> Self {
        let relay = TestRelay::start().await.unwrap();
        let host_home = tempfile::tempdir().unwrap();
        let device_home = tempfile::tempdir().unwrap();
        std::fs::write(
            device_home.path().join("config.toml"),
            "[ui]\nlanguage = 'en'\n",
        )
        .unwrap();
        // Remote control is off: `remote pair` must switch it on.
        std::fs::write(
            host_home.path().join("config.toml"),
            format!(
                "[ui]\nlanguage = 'en'\n[remote]\nrelay_url = \"{}\"\n",
                relay.url()
            ),
        )
        .unwrap();
        let socket = host_home.path().join("d.sock");
        let daemon = pled(host_home.path())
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
        Self {
            relay,
            host_home,
            device_home,
            socket,
            daemon,
        }
    }

    /// `pled --socket S <args>` on the host side.
    fn host(&self, args: &[&str]) -> Command {
        let mut command = pled(self.host_home.path());
        command.arg("--socket").arg(&self.socket).args(args);
        command
    }

    async fn stop(mut self) {
        let stop = self
            .host(&["daemon", "stop", "--force"])
            .output()
            .await
            .unwrap();
        assert!(stop.status.success());
        tokio::time::timeout(Duration::from_secs(15), self.daemon.wait())
            .await
            .expect("the daemon did not exit")
            .unwrap();
    }
}

/// Starts `remote pair` and reads its stdout until the pairing code line shows up.
async fn start_pair(fixture: &Fixture) -> (Child, BufReader<tokio::process::ChildStdout>, String) {
    let mut child = fixture
        .host(&["remote", "pair"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let code = tokio::time::timeout(WAIT, async {
        let mut line = String::new();
        loop {
            line.clear();
            assert!(
                out.read_line(&mut line).await.unwrap() > 0,
                "`remote pair` ended before it printed a code"
            );
            if line.starts_with("pled://pair/") {
                return line.trim().to_owned();
            }
        }
    })
    .await
    .expect("no pairing code in time");
    (child, out, code)
}

async fn rest_of(out: &mut BufReader<tokio::process::ChildStdout>) -> String {
    let mut rest = String::new();
    tokio::time::timeout(
        WAIT,
        tokio::io::AsyncReadExt::read_to_string(out, &mut rest),
    )
    .await
    .expect("`remote pair` did not finish")
    .unwrap();
    rest
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_pair_turns_remote_control_on_pairs_a_device_and_lists_and_revokes_it() {
    let fixture = Fixture::start().await;
    let (mut pair, mut out, code) = start_pair(&fixture).await;
    let config = std::fs::read_to_string(fixture.host_home.path().join("config.toml")).unwrap();
    assert!(config.contains("enabled = true"), "{config}");

    let identity = fixture.device_home.path().join("device.json");
    let phone = pled(fixture.device_home.path())
        .args([
            "remote",
            "connect",
            &code,
            "--name",
            "CLI phone",
            "--identity",
        ])
        .arg(&identity)
        .output()
        .await
        .unwrap();
    let phone_out = String::from_utf8_lossy(&phone.stdout);
    assert!(
        phone.status.success(),
        "{phone_out}\n{}",
        String::from_utf8_lossy(&phone.stderr)
    );
    assert!(phone_out.contains("paired as \"CLI phone\""), "{phone_out}");

    let rest = rest_of(&mut out).await;
    assert!(rest.contains("Paired \"CLI phone\""), "{rest}");
    assert!(pair.wait().await.unwrap().success());

    let devices = fixture.host(&["remote", "devices"]).output().await.unwrap();
    let listed = String::from_utf8_lossy(&devices.stdout);
    assert!(listed.contains("CLI phone"), "{listed}");

    let revoke = fixture
        .host(&["remote", "revoke", "cli PHONE"])
        .output()
        .await
        .unwrap();
    assert!(
        revoke.status.success(),
        "{}",
        String::from_utf8_lossy(&revoke.stderr)
    );
    assert!(String::from_utf8_lossy(&revoke.stdout).contains("Revoked \"CLI phone\""));
    let devices = fixture.host(&["remote", "devices"]).output().await.unwrap();
    assert!(String::from_utf8_lossy(&devices.stdout).contains("No devices are paired"));
    let missing = fixture
        .host(&["remote", "revoke", "CLI phone"])
        .output()
        .await
        .unwrap();
    assert!(!missing.status.success());

    assert!(fixture.relay.frames() > 4, "the relay saw the pairing");
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_cancels_the_offer() {
    let fixture = Fixture::start().await;
    let (mut pair, mut out, code) = start_pair(&fixture).await;
    let pid = pair.id().expect("running") as libc::pid_t;
    // SAFETY: signalling a child this test just spawned and still owns.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGINT) }, 0);
    let rest = rest_of(&mut out).await;
    assert!(rest.contains("Cancelled"), "{rest}");
    assert!(pair.wait().await.unwrap().success());

    let device = pled(fixture.device_home.path())
        .args(["remote", "connect", &code, "--identity"])
        .arg(fixture.device_home.path().join("device.json"))
        .output()
        .await
        .unwrap();
    assert!(!device.status.success(), "a cancelled code must not pair");
    fixture.stop().await;
}
