//! A stdio server behind a `.cmd` shim (`npx` is one) is `cmd.exe` around the real server, which
//! may start helpers of its own. Dropping or shutting down the client ends the whole tree, not
//! just `cmd.exe`.

#![cfg(windows)]

mod support;

use std::collections::BTreeMap;
use std::os::windows::io::{AsRawHandle, HandleOrNull, OwnedHandle};
use std::path::Path;
use std::time::{Duration, Instant};

use pled_harness_mcp::McpClient;
use support::{FAKE_MCP, fake_config_with_env};
use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

/// A running server: the fake server and the idle child it started, held by a process handle
/// each, behind a `.cmd` shim.
struct Tree {
    client: McpClient,
    members: Vec<(&'static str, u32, OwnedHandle)>,
}

fn open_to_wait(pid: u32) -> OwnedHandle {
    // SAFETY: a plain access-rights open of a process id.
    let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    // SAFETY: `raw` is a new handle or null, owned by nothing else.
    OwnedHandle::try_from(unsafe { HandleOrNull::from_raw_handle(raw) }).expect("a live process")
}

fn exits_within(process: &OwnedHandle, limit: Duration) -> bool {
    let millis = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: a valid process handle opened with SYNCHRONIZE.
    unsafe { WaitForSingleObject(process.as_raw_handle(), millis) == WAIT_OBJECT_0 }
}

fn pid_from(file: &Path) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(text) = std::fs::read_to_string(file)
            && let Ok(pid) = text.trim().parse()
        {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "{} never got a pid",
            file.display()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

async fn start_tree(dir: &Path) -> Tree {
    let shim = dir.join("server.cmd");
    std::fs::write(&shim, format!("@echo off\r\n\"{FAKE_MCP}\" %*\r\n")).expect("shim");
    let server_pid = dir.join("server.pid");
    let child_pid = dir.join("child.pid");
    let env = BTreeMap::from([
        (
            "FAKE_MCP_PIDFILE".to_string(),
            server_pid.display().to_string(),
        ),
        (
            "FAKE_MCP_CHILD_PIDFILE".to_string(),
            child_pid.display().to_string(),
        ),
    ]);
    let mut cfg = fake_config_with_env(false, 10, env);
    cfg.command = shim.display().to_string();

    let client = McpClient::start("shim", &cfg, None)
        .await
        .expect("the shim starts and answers initialize");
    assert!(client.is_alive());
    let members = vec![
        ("server", pid_from(&server_pid)),
        ("child", pid_from(&child_pid)),
    ]
    .into_iter()
    .map(|(what, pid)| (what, pid, open_to_wait(pid)))
    .collect();
    Tree { client, members }
}

fn assert_all_gone(members: &[(&str, u32, OwnedHandle)]) {
    for (what, pid, process) in members {
        assert!(
            exits_within(process, Duration::from_secs(10)),
            "the {what} (pid {pid}) outlived the client"
        );
    }
}

#[tokio::test]
async fn dropping_the_client_ends_the_shims_whole_tree() {
    let dir = tempfile::tempdir().expect("tempdir");
    let Tree { client, members } = start_tree(dir.path()).await;

    drop(client);

    assert_all_gone(&members);
}

#[tokio::test]
async fn shutting_the_client_down_ends_the_shims_whole_tree() {
    let dir = tempfile::tempdir().expect("tempdir");
    let Tree { client, members } = start_tree(dir.path()).await;

    client.shutdown().await;

    assert_all_gone(&members);
    drop(client);
}
