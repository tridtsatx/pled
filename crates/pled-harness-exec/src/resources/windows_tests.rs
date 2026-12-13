//! The Windows sampler against the real machine.

use std::time::Instant;

use pled_harness_types::{SessionId, TaskId};

use super::*;
use crate::resources::sampler::disk_space;

#[test]
fn host_memory_and_disk_space_come_from_the_system() {
    let host = WindowsSampler
        .host(&std::env::temp_dir())
        .expect("memory status");
    assert!(host.total > 0);
    assert!(host.available > 0 && host.available <= host.total);
    assert!(host.disk_free.is_some_and(|free| free > 0));
    // A path that does not exist yet is measured on its nearest ancestor.
    let space = disk_space(&std::env::temp_dir().join("not-there").join("deeper"))
        .expect("disk space of the temp dir's volume");
    assert!(space.total > 0 && space.free <= space.total);
}

#[tokio::test]
async fn a_task_tree_is_measured_through_its_job() {
    let mut cmd = tokio::process::Command::new("ping");
    cmd.args(["-n", "30", "127.0.0.1"])
        .stdout(std::process::Stdio::null());
    let session = SessionId::generate();
    let (mut child, _job) =
        crate::job::spawn(&mut cmd, None, false, Some(&session)).expect("spawned in a job");
    let root = TreeRoot {
        id: TaskId::generate(),
        pgid: child.id().expect("running"),
        started: Instant::now(),
        protected: false,
    };

    let samples = WindowsSampler.trees(std::slice::from_ref(&root));
    let _ = child.kill().await;

    assert_eq!(samples.len(), 1, "{samples:?}");
    assert!(samples[0].rss > 0);
    // A pid that is no task's root is not sampled.
    let stranger = TreeRoot {
        pgid: std::process::id(),
        ..root
    };
    assert!(WindowsSampler.trees(&[stranger]).is_empty());
}
