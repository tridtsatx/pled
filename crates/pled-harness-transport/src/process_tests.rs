//! Real processes in real Job Objects, started the way a transport starts a CLI: by name,
//! through [`launcher::command`], behind a `.cmd` shim as an npm-installed `claude` is.

use std::os::windows::io::{AsRawHandle, HandleOrNull, OwnedHandle};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

use super::*;
use crate::TransportError;
use crate::launcher;

/// `start /b` runs one `ping` beside the shim's own: with `cmd.exe`, a tree of three.
const TREE_SHIM: &str =
    "@echo off\r\nstart /b ping -n 60 127.0.0.1 >nul\r\nping -n 60 127.0.0.1 >nul\r\n";

/// A `PATH` entry (as `extra_env` takes it) that puts `dir` before the real `PATH`.
fn path_with(dir: &Path) -> (String, String) {
    let mut dirs = vec![dir.to_path_buf()];
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    let joined = std::env::join_paths(dirs).expect("a PATH");
    ("PATH".to_string(), joined.to_string_lossy().into_owned())
}

/// The command a transport would build for the program `name`, found in `dir`.
fn shim_command(dir: &Path, name: &str) -> Command {
    let mut cmd = launcher::command(Path::new(name), &[], &[], &[path_with(dir)]);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    cmd
}

fn open_to_wait(pid: u32) -> Option<OwnedHandle> {
    // SAFETY: a plain access-rights open of a process id.
    let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    // SAFETY: `raw` is a new handle or null, owned by nothing else.
    OwnedHandle::try_from(unsafe { HandleOrNull::from_raw_handle(raw) }).ok()
}

fn exits_within(process: &OwnedHandle, limit: Duration) -> bool {
    let millis = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: a valid process handle opened with SYNCHRONIZE.
    unsafe { WaitForSingleObject(process.as_raw_handle(), millis) == WAIT_OBJECT_0 }
}

/// The processes of `tree` once there are `count` of them, each pinned by a handle.
async fn members_when(tree: &ProcessTree, count: usize) -> Vec<(u32, OwnedHandle)> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let pids = tree.job.process_ids();
        if pids.len() >= count {
            let pinned: Vec<_> = pids
                .iter()
                .filter_map(|pid| open_to_wait(*pid).map(|handle| (*pid, handle)))
                .collect();
            if pinned.len() == pids.len() {
                return pinned;
            }
        }
        assert!(
            Instant::now() < deadline,
            "the tree never reached {count} processes: {pids:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_kill_ends_the_cmd_shim_and_everything_it_started() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("shim.cmd"), TREE_SHIM).expect("shim");
    let mut cmd = shim_command(dir.path(), "shim");
    assert!(
        Path::new(cmd.as_std().get_program()).ends_with("shim.cmd"),
        "the bare name resolved to the shim: {:?}",
        cmd.as_std().get_program()
    );
    let (mut child, tree) = spawn_tree(&mut cmd).expect("the shim starts");

    let members = members_when(&tree, 3).await;
    // Ctrl-Break needs a console to attach to; either way the kill that follows ends the tree.
    let _ = tree.terminate();
    tree.kill();

    for (pid, process) in &members {
        assert!(
            exits_within(process, Duration::from_secs(10)),
            "process {pid} survived the kill"
        );
    }
    tokio::time::timeout(Duration::from_secs(10), child.wait())
        .await
        .expect("the shim's cmd.exe is reaped")
        .expect("wait");
}

#[tokio::test]
async fn dropping_the_tree_ends_it_too() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("shim.cmd"), TREE_SHIM).expect("shim");
    let mut cmd = shim_command(dir.path(), "shim");
    let (child, tree) = spawn_tree(&mut cmd).expect("the shim starts");
    let members = members_when(&tree, 3).await;

    // The owners go without a kill: the job closes with its last handle.
    drop(tree);
    drop(child);

    for (pid, process) in &members {
        assert!(
            exits_within(process, Duration::from_secs(10)),
            "process {pid} outlived its owner"
        );
    }
}

#[tokio::test]
async fn a_cmd_shim_receives_every_argument_as_given() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("args.txt");
    std::fs::write(
        dir.path().join("echoargs.cmd"),
        "@echo off\r\nsetlocal EnableDelayedExpansion\r\nset \"a1=%~1\"\r\nset \"a2=%~2\"\r\n\
         set \"a3=%~3\"\r\n> \"%~dp0args.txt\" (\r\necho(!a1!\r\necho(!a2!\r\necho(!a3!\r\n)\r\n",
    )
    .expect("shim");
    let mut cmd = shim_command(dir.path(), "echoargs");
    cmd.args(["--model", "two words", "a&b"]);
    let (mut child, _tree) = spawn_tree(&mut cmd).expect("the shim starts");
    let status = tokio::time::timeout(Duration::from_secs(15), child.wait())
        .await
        .expect("the shim ends")
        .expect("wait");

    assert!(status.success(), "{status}");
    let lines = std::fs::read_to_string(out).expect("the shim wrote its arguments");
    assert_eq!(
        lines.lines().collect::<Vec<_>>(),
        ["--model", "two words", "a&b"]
    );
}

#[tokio::test]
async fn an_argument_cmd_exe_cannot_carry_is_a_batch_arguments_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("shim.cmd"), "@echo off\r\n").expect("shim");
    let mut cmd = shim_command(dir.path(), "shim");
    cmd.arg("first line\nsecond line");

    let refusal = spawn_tree(&mut cmd).expect_err("std refuses a newline for a batch file");
    match launcher::spawn_error(&cmd, "shim", refusal) {
        TransportError::BatchArguments { command, reason } => {
            assert_eq!(command, "shim");
            assert!(!reason.is_empty());
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_program_nobody_installed_is_not_found() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut cmd = shim_command(dir.path(), "pled-no-such-cli");
    let error = spawn_tree(&mut cmd).expect_err("nothing to start");
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
}
