//! A task command under a non-POSIX login shell runs in bash, and a kill
//! reaches `tail` although `timeout` moved it out of the task's process group.
//!
//! Its own test binary with a single test: the shell is resolved once per
//! process from `SHELL`, which has to be set before anything reads it.

#![cfg(target_os = "linux")]

use std::ffi::OsStr;
use std::path::Path;
use std::time::{Duration, Instant};

use pled_harness_exec::{TaskManager, TaskSpec};
use pled_harness_types::{AgentId, ExecConfig, SessionId, TaskStatus};

const MARK: &str = "PLED_TREE_KILL_MARK";

#[test]
fn a_kill_under_a_fish_login_shell_leaves_no_tail() {
    // SAFETY: the only test of this binary, before it starts a thread of its
    // own: nothing reads the environment concurrently.
    unsafe { std::env::set_var("SHELL", "/nonexistent/bin/fish") };
    let shell = pled_harness_exec::shell::task_shell();
    assert_eq!(shell.file_name(), Some(OsStr::new("bash")), "{shell:?}");

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        // bash execs a lone command; the compound one keeps bash as the root.
        for (index, command) in [
            "timeout 30 tail -f /dev/null",
            "cd /tmp && timeout 30 tail -f /dev/null && echo ok",
        ]
        .into_iter()
        .enumerate()
        {
            kill_leaves_nothing(command, &format!("{}-{index}", std::process::id())).await;
        }
    });
}

async fn kill_leaves_nothing(command: &str, mark: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let mgr = TaskManager::new(tmp.path().join("spool"), ExecConfig::default());
    let mut spec = TaskSpec::new(
        SessionId::generate(),
        AgentId::generate(),
        command,
        tmp.path(),
    );
    spec.env.push((MARK.to_string(), mark.to_string()));
    let info = mgr.spawn(spec).await.unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    while !marked(mark).iter().any(|(_, comm)| comm == "tail") {
        assert!(Instant::now() < deadline, "{command}: tail never started");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let started = Instant::now();
    mgr.kill(&info.id).await.unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{command}: kill took {:?}",
        started.elapsed()
    );
    assert_eq!(
        mgr.info(&info.id).unwrap().status,
        TaskStatus::Killed,
        "{command}"
    );

    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        let left = marked(mark);
        if left.is_empty() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "{command}: survived the kill: {left:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Live (non-zombie) processes whose environment carries `MARK=mark`, with
/// their command names. Processes of other users are unreadable and skipped.
fn marked(mark: &str) -> Vec<(u32, String)> {
    let wanted = format!("{MARK}={mark}");
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    dir.flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            std::fs::read(format!("/proc/{pid}/environ")).is_ok_and(|env| {
                env.split(|byte| *byte == 0)
                    .any(|var| var == wanted.as_bytes())
            })
        })
        .filter(|pid| !zombie(*pid))
        .map(|pid| {
            let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
            (pid, comm.trim().to_string())
        })
        .collect()
}

fn zombie(pid: u32) -> bool {
    std::fs::read_to_string(Path::new("/proc").join(pid.to_string()).join("stat")).map_or(
        true,
        |stat| {
            stat.rsplit_once(") ")
                .and_then(|(_, rest)| rest.split_whitespace().next())
                .is_none_or(|state| state == "Z")
        },
    )
}
