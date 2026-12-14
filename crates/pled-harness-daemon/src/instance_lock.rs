//! One daemon per runtime dir: an exclusive lock on `daemon.lock`, held for the whole life
//! of the process.
//!
//! The socket probe in `pled_harness_ipc::bind` cannot exclude two daemons starting at the
//! same moment (both see no listener, both bind). The OS releases this lock when the process
//! exits, however it exits, so there is no stale-lock case. The file itself is never removed:
//! removing it would let a late starter lock a new file while the old one is still held.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

use crate::DaemonError;

#[cfg(test)]
#[path = "instance_lock_tests.rs"]
mod instance_lock_tests;

/// The held lock; dropping it (or exiting) releases it.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
}

impl InstanceLock {
    /// Takes the lock on `lock_file`, creating it (and its directory) if needed. Another
    /// holder is `SocketBusy` for `socket`: the same error as a daemon answering on it.
    pub fn acquire(lock_file: &Path, socket: &Path) -> Result<Self, DaemonError> {
        if let Some(parent) = lock_file.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(DaemonError::Io)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(lock_file)
            .map_err(DaemonError::Io)?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: file }),
            Err(TryLockError::WouldBlock) => Err(DaemonError::SocketBusy {
                path: socket.to_path_buf(),
            }),
            Err(TryLockError::Error(error)) => Err(DaemonError::Io(error)),
        }
    }
}
