//! Real processes: a kill reaches what left the task's process group.

use std::path::Path;
use std::time::{Duration, Instant};

use pled_harness_types::{AgentId, ExecConfig, SessionId, TaskStatus};

use crate::manager::{TaskManager, WaitResult};
use crate::spec::TaskSpec;
use crate::tree::{ProcessTree, Signal};

fn read_pid(path: &Path) -> i32 {
    std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("pid file {path:?}: {error}"))
        .trim()
        .parse()
        .expect("pid")
}

/// Alive and not a zombie.
fn running(pid: i32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(") ")
            .and_then(|(_, rest)| rest.split_whitespace().next())
            .is_some_and(|state| state != "Z")
    })
}

async fn wait_for_file(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !path.exists() || std::fs::metadata(path).is_ok_and(|meta| meta.len() == 0) {
        assert!(Instant::now() < deadline, "{path:?} never appeared");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn gone_soon(pid: i32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if !running(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

/// The escapee is started by a subshell that exits at once, so it is orphaned
/// inside the task before any kill — adopted by the root (a child subreaper),
/// not by init — and it ignores SIGTERM, so it outlives the root's death and
/// is known only from the walk made before the first signal.
/// Every process here ends by itself within 30 s should the test fail.
#[tokio::test(flavor = "multi_thread")]
async fn a_detached_orphan_that_ignores_sigterm_dies_with_the_kill() {
    let tmp = tempfile::tempdir().unwrap();
    let mgr = TaskManager::new(tmp.path().join("spool"), ExecConfig::default());
    let pid_file = tmp.path().join("escaped.pid");
    let command = format!(
        "sh -c '(setsid sh -c \"trap \\\"\\\" TERM; echo \\$\\$ > {pid}; \
           exec sleep 30\" &); sleep 30'",
        pid = pid_file.display()
    );
    let spec = TaskSpec::new(
        SessionId::generate(),
        AgentId::generate(),
        command,
        tmp.path(),
    );
    let info = mgr.spawn(spec).await.unwrap();
    wait_for_file(&pid_file).await;
    let escaped = read_pid(&pid_file);

    let started = Instant::now();
    mgr.kill(&info.id).await.unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(mgr.info(&info.id).unwrap().status, TaskStatus::Killed);
    assert!(
        gone_soon(escaped).await,
        "escaped process {escaped} survived the kill"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_timeout_reaches_a_descendant_that_left_the_group() {
    let tmp = tempfile::tempdir().unwrap();
    let mgr = TaskManager::new(tmp.path().join("spool"), ExecConfig::default());
    let pid_file = tmp.path().join("timeout.pid");
    // `timeout` puts itself and its child in a group of their own.
    let command = format!(
        "timeout 30 sh -c 'echo $$ > {pid}; exec sleep 30'; echo unreachable",
        pid = pid_file.display()
    );
    let mut spec = TaskSpec::new(
        SessionId::generate(),
        AgentId::generate(),
        command,
        tmp.path(),
    );
    spec.timeout = Some(Duration::from_secs(1));
    let info = mgr.spawn(spec).await.unwrap();
    wait_for_file(&pid_file).await;
    let escaped = read_pid(&pid_file);

    // The timeout fires 1 s in and the task ends right after; a pipe held
    // open by the escapee would add the whole 3 s drain grace.
    let ended = match mgr.wait(&info.id, Duration::from_secs(2), false).await {
        WaitResult::Ended(ended) => ended,
        other => panic!("expected Ended within 2 s, got {other:?}"),
    };
    assert_eq!(ended.status, TaskStatus::Failed);
    assert!(
        gone_soon(escaped).await,
        "{escaped} outlived the timed out task"
    );
}

fn state_of(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, rest) = stat.rsplit_once(") ")?;
    rest.split_whitespace().next().map(str::to_string)
}

/// The supervisor signals the group in this window: exited, not yet reaped,
/// so the pid (and group id) cannot have been handed to anyone else.
#[tokio::test(flavor = "multi_thread")]
async fn the_exit_watch_fires_before_the_reap() {
    let mut child = tokio::process::Command::new("true")
        .process_group(0)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let pid = child.id().unwrap();
    let tree = ProcessTree::new(Some(pid), None);
    let watch = tree
        .exit_watch()
        .expect("pidfd is available on this kernel");
    tokio::time::timeout(Duration::from_secs(5), watch.exited())
        .await
        .expect("the exit is seen")
        .expect("the root is ours to watch");
    assert_eq!(
        state_of(pid).as_deref(),
        Some("Z"),
        "reaped before the signal window"
    );
    assert!(child.wait().await.unwrap().success());
}

/// Once released (the root is about to be reaped), the group id may be
/// recycled: no group signal goes out, only the root by identity.
#[tokio::test(flavor = "multi_thread")]
async fn a_released_group_is_never_signalled() {
    let tmp = tempfile::tempdir().unwrap();
    let pid_file = tmp.path().join("member.pid");
    let mut child = tokio::process::Command::new("sh")
        .arg("-c")
        .arg(format!("sleep 30 & echo $! > {}; wait", pid_file.display()))
        .process_group(0)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let tree = ProcessTree::new(child.id(), None);
    wait_for_file(&pid_file).await;
    let member = read_pid(&pid_file);

    tree.release_group();
    tree.signal_group(Signal::Kill);
    tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .expect("the root itself is still signalled")
        .unwrap();
    let survived = running(member);
    // SAFETY: a plain signal syscall on the `sleep` this test started.
    unsafe { libc::kill(member, libc::SIGKILL) };
    assert!(survived, "the group was signalled after its release");
}
