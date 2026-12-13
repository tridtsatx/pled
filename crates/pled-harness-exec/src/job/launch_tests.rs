use super::*;
use pled_harness_sandbox::{NetworkPolicy, SandboxMode, SandboxPolicy};
use tokio::io::AsyncReadExt;

#[tokio::test]
async fn restricted_process_is_born_in_the_capped_job_and_keeps_its_pipes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let exe = std::env::current_exe().unwrap();
    let mut cmd = Command::new(exe);
    cmd.current_dir(&root).args([
        "--ignored",
        "--exact",
        "job::launch::launch_tests::report_and_wait",
        "--nocapture",
    ]);
    let policy = SandboxPolicy {
        mode: SandboxMode::Strict,
        network: NetworkPolicy::Blocked,
        writable_roots: vec![root.clone()],
        ..SandboxPolicy::off(root.clone(), root)
    };
    let launch = Arc::new(SandboxLaunch::new(Arc::new(policy), None));
    let cap = 512 << 20;
    let (mut child, job) = super::launch(cmd, Some(launch), Some(cap), false, None)
        .await
        .unwrap();
    assert_eq!(job.memory_limit(), Some(cap));
    assert!(job.process_ids().contains(&job.root));
    assert!(job.contains_pid(job.root));
    assert!(!job.contains_pid(std::process::id()));
    let mut buf = [0; 7];
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        child.stderr.take().unwrap().read_exact(&mut buf),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(&buf, b"offline");
    job.terminate();
    assert_eq!(
        child.wait().await.unwrap().code(),
        Some(super::super::KILLED as i32)
    );
}

#[test]
#[ignore = "restricted_process_is_born_in_the_capped_job_and_keeps_its_pipes child"]
fn report_and_wait() {
    assert_eq!(std::env::var("CARGO_NET_OFFLINE").unwrap(), "true");
    eprint!("offline");
    std::thread::sleep(std::time::Duration::from_secs(30));
}
