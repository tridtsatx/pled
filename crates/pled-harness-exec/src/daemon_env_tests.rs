//! `set_daemon_socket`: a command learns which daemon and session started it.

use std::path::PathBuf;
use std::time::Duration;

use pled_harness_types::{AgentId, ExecConfig, SessionId};

use crate::manager::{TaskManager, WaitResult};
use crate::spec::TaskSpec;

async fn output_of(mgr: &TaskManager, session: &SessionId) -> String {
    let spec = TaskSpec::new(
        session.clone(),
        AgentId::generate(),
        "printf '%s|%s' \"${PLED_SOCKET-unset}\" \"${PLED_SESSION-unset}\"",
        std::env::current_dir().unwrap(),
    );
    let info = mgr.spawn(spec).await.unwrap();
    assert!(matches!(
        mgr.wait(&info.id, Duration::from_secs(10), false).await,
        WaitResult::Ended(_)
    ));
    tokio::fs::read_to_string(&info.output_path).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_gets_the_pled_executable_once_the_daemon_names_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mgr = TaskManager::new(tmp.path().to_path_buf(), ExecConfig::default());
    let session = SessionId::new("ses_exe_test");
    let read_exe = || async {
        let spec = TaskSpec::new(
            session.clone(),
            AgentId::generate(),
            "printf '%s' \"${PLED_EXE-unset}\"",
            std::env::current_dir().unwrap(),
        );
        let info = mgr.spawn(spec).await.unwrap();
        assert!(matches!(
            mgr.wait(&info.id, Duration::from_secs(10), false).await,
            WaitResult::Ended(_)
        ));
        tokio::fs::read_to_string(&info.output_path).await.unwrap()
    };

    assert_eq!(read_exe().await, "unset");
    mgr.set_pled_exe(PathBuf::from("/opt/Pled.app/Contents/MacOS/pled"));
    assert_eq!(read_exe().await, "/opt/Pled.app/Contents/MacOS/pled");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_gets_the_daemon_socket_and_its_own_session() {
    let tmp = tempfile::tempdir().unwrap();
    let mgr = TaskManager::new(tmp.path().to_path_buf(), ExecConfig::default());
    let session = SessionId::new("ses_env_test");

    // Nothing is set until the daemon says which socket it listens on.
    assert_eq!(output_of(&mgr, &session).await, "unset|unset");

    mgr.set_daemon_socket(PathBuf::from("/run/pled/daemon.sock"));
    assert_eq!(
        output_of(&mgr, &session).await,
        "/run/pled/daemon.sock|ses_env_test"
    );
    let other = SessionId::new("ses_other");
    assert_eq!(
        output_of(&mgr, &other).await,
        "/run/pled/daemon.sock|ses_other"
    );
}
