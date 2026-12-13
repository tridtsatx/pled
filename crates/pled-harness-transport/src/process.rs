//! An external CLI as the root of a process tree, and the way to stop the tree.
//!
//! The CLIs are launchers: Claude Code is node behind a shim, Antigravity starts helpers.
//! Stopping only the child would leave the rest running, so each CLI is spawned as the root of
//! a tree the OS can signal as a whole:
//!
//! - **Unix:** the child leads a process group of its own; stop is `SIGTERM` to the group, then
//!   `SIGKILL`.
//! - **Windows:** the child is created suspended inside a Job Object (`pled-harness-exec`'s,
//!   the one every task runs in) and resumed once it is in; stop is Ctrl-Break to the child's
//!   process group, then `TerminateJobObject`. The job also kills what is left when its last
//!   owner is dropped, so a transport that is dropped never leaks a tree.

use std::io;

use tokio::process::{Child, Command};

/// The tree a spawned CLI roots, signalled as a whole.
#[derive(Clone, Debug)]
pub(crate) struct ProcessTree {
    /// The group's id, which is the leader's pid. Only valid while the leader is unreaped (a
    /// reaped pid can be given to another process), so the callers keep a flag that says so.
    #[cfg(unix)]
    pgid: u32,
    #[cfg(windows)]
    job: std::sync::Arc<pled_harness_exec::job::Job>,
}

/// Spawn `cmd` as the root of a [`ProcessTree`].
pub(crate) fn spawn_tree(cmd: &mut Command) -> io::Result<(Child, ProcessTree)> {
    #[cfg(unix)]
    {
        cmd.process_group(0);
        let child = cmd.spawn()?;
        let pgid = child.id().unwrap_or(0);
        Ok((child, ProcessTree { pgid }))
    }
    #[cfg(windows)]
    {
        let (child, job) = pled_harness_exec::job::spawn_tree(cmd)?;
        Ok((child, ProcessTree { job }))
    }
}

impl ProcessTree {
    /// Ask the tree to stop: `SIGTERM` to the group, Ctrl-Break to the process group. `true`
    /// when the request went out, so waiting a moment for the CLI to act on it makes sense.
    /// Ctrl-Break needs a console to reach the CLI's own, which a daemon started from a
    /// terminal does not have; it is `false` there, and the caller goes straight to [`kill`].
    ///
    /// [`kill`]: ProcessTree::kill
    pub(crate) fn terminate(&self) -> bool {
        #[cfg(unix)]
        {
            self.signal(SIGTERM)
        }
        #[cfg(windows)]
        {
            match self.job.interrupt() {
                Ok(()) => true,
                Err(error) => {
                    log::debug!("no Ctrl-Break for the CLI's tree: {error}");
                    false
                }
            }
        }
    }

    /// End every process of the tree.
    pub(crate) fn kill(&self) {
        #[cfg(unix)]
        {
            self.signal(SIGKILL);
        }
        #[cfg(windows)]
        self.job.terminate();
    }

    #[cfg(unix)]
    fn signal(&self, signal: i32) -> bool {
        match i32::try_from(self.pgid) {
            // Safety: `pgid > 0` is the group `spawn_tree` created for the child (the leader is
            // unreaped, see the field), never group 0 or -1 which would reach everything.
            Ok(pgid) if pgid > 0 => unsafe { killpg(pgid, signal) == 0 },
            _ => false,
        }
    }
}

#[cfg(unix)]
const SIGTERM: i32 = 15;
#[cfg(unix)]
const SIGKILL: i32 = 9;

#[cfg(unix)]
unsafe extern "C" {
    fn killpg(pgrp: i32, sig: i32) -> i32;
}

#[cfg(all(test, windows))]
#[path = "process_tests.rs"]
mod process_tests;
