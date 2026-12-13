//! Real processes in real Job Objects: a kill ends a task's whole tree, the
//! memory cap stops a hog, Ctrl-Break reaches a task from a daemon without a
//! console, and a oneshot takes what it started in the background with it.
//!
//! Children that are not `cmd`/`ping` are this test binary running one of the
//! ignored role tests below.

use std::process::Stdio;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
use windows_sys::Win32::System::Threading::{
    DETACHED_PROCESS, PROCESS_NAME_WIN32, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
    WaitForSingleObject,
};

use super::*;
use crate::tree::{ProcessTree, Signal};

/// How a process ended by the console's default Ctrl-Break handler exits.
const STATUS_CONTROL_C_EXIT: i32 = 0xC000_013A_u32 as i32;

/// This test binary, running only the ignored test `name`.
fn role(name: &str) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(std::env::current_exe().expect("the test binary"));
    cmd.args(["--ignored", "--exact", &format!("job::job_tests::{name}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

fn exits_within(process: &OwnedHandle, limit: Duration) -> bool {
    let millis = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: a valid process handle opened with SYNCHRONIZE.
    unsafe { WaitForSingleObject(process.as_raw_handle(), millis) == WAIT_OBJECT_0 }
}

fn image_name(process: &OwnedHandle) -> String {
    let mut buffer = [0u16; 512];
    let mut len = buffer.len() as u32;
    // SAFETY: a valid process handle with query rights and a buffer of `len` units.
    let ok = unsafe {
        QueryFullProcessImageNameW(
            process.as_raw_handle(),
            PROCESS_NAME_WIN32,
            buffer.as_mut_ptr(),
            &mut len,
        )
    };
    assert_ne!(ok, 0, "{}", io::Error::last_os_error());
    String::from_utf16_lossy(&buffer[..len as usize])
}

#[tokio::test]
async fn a_kill_ends_the_child_and_its_grandchild() {
    // `start /b`: a ping that is cmd's child but lives on its own.
    let mut cmd = tokio::process::Command::new("cmd");
    cmd.raw_arg("/c start /b ping -n 30 127.0.0.1 & ping -n 30 127.0.0.1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let (mut child, job) = spawn(&mut cmd, None, false, None).expect("spawned in a job");

    let deadline = Instant::now() + Duration::from_secs(10);
    let members = loop {
        let members = job.members(PROCESS_SYNCHRONIZE);
        let pings = members
            .iter()
            .filter(|(_, process)| {
                image_name(process)
                    .to_ascii_lowercase()
                    .ends_with("\\ping.exe")
            })
            .count();
        if pings == 2 {
            break members;
        }
        assert!(Instant::now() < deadline, "the pings never started");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let root = child.id().expect("running");
    assert!(members.iter().any(|(pid, _)| *pid == root));

    // The supervisor's kill path.
    ProcessTree::new(Some(root), None)
        .with_job(job)
        .signal_tree(Signal::Kill);

    for (pid, process) in &members {
        assert!(
            exits_within(process, Duration::from_secs(10)),
            "{pid} ({}) survived the kill",
            image_name(process)
        );
    }
    let status = child.wait().await.expect("reaped");
    assert_eq!(status.code(), Some(KILLED as i32));
}

#[test]
#[ignore = "a role of a_memory_cap_stops_an_allocation_hog"]
fn allocation_hog() {
    let mut held: Vec<Vec<u8>> = Vec::new();
    loop {
        // Written, so the pages are committed and not just reserved.
        held.push(vec![7u8; 16 << 20]);
    }
}

#[tokio::test]
async fn a_memory_cap_stops_an_allocation_hog() {
    let cap = 256 << 20;
    let (mut child, job) =
        spawn(&mut role("allocation_hog"), Some(cap), false, None).expect("spawned in a job");
    assert_eq!(job.memory_limit(), Some(cap));

    let status = tokio::time::timeout(Duration::from_secs(60), child.wait())
        .await
        .expect("the hog outlived its cap")
        .expect("reaped");
    assert!(!status.success(), "{status:?}");
}

/// The file the sleeper creates once it runs (its console is set up by then).
const READY: &str = "PLED_JOB_TEST_READY";

#[test]
#[ignore = "a role of ctrl_break_reaches_a_task_from_a_daemon_without_a_console"]
fn sleeper() {
    std::fs::write(std::env::var_os(READY).expect("READY set"), b"").expect("ready file");
    std::thread::sleep(Duration::from_secs(60));
}

/// The daemon's half, started without a console: runs a sleeper task,
/// interrupts it once it runs, and exits with the sleeper's exit code, or
/// 10000 + the OS error when the interrupt could not be sent.
#[tokio::test]
#[ignore = "a role of ctrl_break_reaches_a_task_from_a_daemon_without_a_console"]
async fn console_less_daemon() {
    let ready = std::path::PathBuf::from(std::env::var_os(READY).expect("READY set"));
    let (mut child, job) = spawn(&mut role("sleeper"), None, false, None).expect("spawned");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ready.exists() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    if let Err(error) = job.interrupt() {
        std::process::exit(10_000 + error.raw_os_error().unwrap_or(0));
    }
    let code = match tokio::time::timeout(Duration::from_secs(10), child.wait()).await {
        Ok(Ok(status)) => status.code().unwrap_or(-1),
        Ok(Err(_)) | Err(_) => -1,
    };
    std::process::exit(code);
}

#[tokio::test]
async fn ctrl_break_reaches_a_task_from_a_daemon_without_a_console() {
    let dir = tempfile::tempdir().expect("temp dir");
    let mut daemon = role("console_less_daemon");
    daemon
        .env(READY, dir.path().join("ready"))
        .creation_flags(DETACHED_PROCESS)
        .kill_on_drop(true);
    let status = tokio::time::timeout(
        Duration::from_secs(60),
        daemon.spawn().expect("spawned").wait(),
    )
    .await
    .expect("the daemon half hung")
    .expect("reaped");
    assert_eq!(
        status.code(),
        Some(STATUS_CONTROL_C_EXIT),
        "the sleeper did not end on Ctrl-Break"
    );
}

#[tokio::test]
async fn a_oneshot_takes_its_background_process_with_it() {
    let started = Instant::now();
    let args = [
        "/c".to_string(),
        "start /b ping -n 30 127.0.0.1 >NUL & echo done".to_string(),
    ];
    let out = crate::oneshot::run_capture(
        "cmd",
        &args,
        &std::env::temp_dir(),
        Duration::from_secs(20),
        4096,
    )
    .await
    .expect("ran");
    assert!(out.success(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "done");
    // The ping holds the output pipes: they close this early only because its
    // job ended with cmd, not after its 30 s or the 3 s drain grace.
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}
