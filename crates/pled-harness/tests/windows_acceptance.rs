//! W01: the Cargo binary, or a staged release from the same revision. See docs/testing/windows-acceptance.md.
#![cfg(windows)]

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use pled_harness_config::Paths;
use tokio::process::Child;
use tokio::time::timeout;

#[path = "windows_acceptance/distribution.rs"]
mod distribution;
#[path = "windows_acceptance/pipe.rs"]
mod pipe;
#[path = "windows_acceptance/registration.rs"]
mod registration;
#[path = "windows_acceptance/tools.rs"]
mod tools;

fn pled_exe() -> PathBuf {
    let exe = env::var_os("W01_PLED_EXE").unwrap_or_else(|| env!("CARGO_BIN_EXE_pled").into());
    std::path::absolute(exe).unwrap()
}

fn command(exe: &Path, root: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.current_dir(root).env_clear().stdin(Stdio::null());
    for key in [
        "SystemRoot",
        "SystemDrive",
        "WINDIR",
        "COMSPEC",
        "PATHEXT",
        "PROCESSOR_ARCHITECTURE",
        "ProgramData",
        "ProgramFiles",
        "USERNAME",
        "USERDOMAIN",
        "COMPUTERNAME",
    ] {
        if let Some(value) = env::var_os(key) {
            cmd.env(key, value);
        }
    }
    let system = PathBuf::from(env::var_os("SystemRoot").unwrap()).join("System32");
    let path = env::join_paths([&system, &system.join(r"WindowsPowerShell\v1.0")]).unwrap();
    cmd.env("PATH", path)
        .env("HOME", root)
        .env("USERPROFILE", root)
        .env("TEMP", root)
        .env("TMP", root)
        .env("APPDATA", root.join("roaming"))
        .env("LOCALAPPDATA", root.join("local"))
        .env("PLED_HOME", root.join("home"))
        // Do not import the real user's registry environment in a detached process.
        .env("PLED_LOGIN_ENV", "1")
        .env("PLED_MOCK_PROVIDER", "1")
        .env("NO_PROXY", "*");
    cmd
}

fn pled(root: &Path) -> Command {
    command(&pled_exe(), root)
}

async fn checked(cmd: Command, args: &[&str]) -> Output {
    let output = timeout(
        Duration::from_secs(120),
        tokio::process::Command::from(cmd)
            .args(args)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("W01 child timed out")
    .expect("start W01 child");
    assert!(output.status.success(), "{output:?}");
    output
}

// Own the foreground process so even a failed assertion cannot leave a daemon running.
async fn serve(root: &Path, cmd: Command) -> Child {
    let paths = Paths::under(&root.join("home"));
    let mut daemon = tokio::process::Command::from(cmd)
        .arg("serve")
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    assert!(
        pled_harness_client::daemon_ctl::wait_for_socket(
            &paths.socket_path(),
            Duration::from_secs(30)
        )
        .await,
        "daemon did not start: {:?}; log: {:?}",
        daemon.try_wait(),
        std::fs::read_to_string(paths.daemon_log())
    );
    daemon
}

async fn stop(root: &Path, mut daemon: Child) {
    checked(pled(root), &["daemon", "stop", "--force"]).await;
    let status = timeout(Duration::from_secs(15), daemon.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success(), "{status}");
}
