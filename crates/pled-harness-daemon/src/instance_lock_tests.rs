use super::*;
use crate::DaemonError;

#[test]
fn a_second_lock_fails_while_the_first_is_held_and_works_after_it_is_dropped() {
    let dir = tempfile::tempdir().expect("tempdir");
    let lock_file = dir.path().join("run").join("daemon.lock");
    let socket = dir.path().join("run").join("daemon.sock");

    let first = InstanceLock::acquire(&lock_file, &socket).expect("first lock");
    match InstanceLock::acquire(&lock_file, &socket) {
        Err(DaemonError::SocketBusy { path }) => assert_eq!(path, socket),
        other => panic!("expected SocketBusy, got {other:?}"),
    }

    drop(first);
    InstanceLock::acquire(&lock_file, &socket).expect("lock after the first is dropped");
}
