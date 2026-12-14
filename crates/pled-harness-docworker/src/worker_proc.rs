//! The spawned worker process, owned so that it cannot outlive the call that started it:
//! dropping a [`WorkerProc`] that was not reaped kills it and waits for it.

use std::io;
use std::process::{Child, Command, ExitStatus};

use crate::limits::{CPU_GRACE_SECS, WorkerLimits};

pub(crate) struct WorkerProc {
    pub(crate) child: Child,
    reaped: bool,
    #[cfg(windows)]
    job: crate::sandbox_windows::WorkerJob,
}

impl WorkerProc {
    /// Spawn `cmd` under the OS limits of `limits` (see `sandbox_unix` / `sandbox_windows`).
    pub(crate) fn spawn(cmd: &mut Command, limits: &WorkerLimits) -> io::Result<Self> {
        #[cfg(unix)]
        {
            let cpu_secs = limits.timeout_secs.max(1).saturating_add(CPU_GRACE_SECS);
            let child = crate::sandbox_unix::spawn_isolated(cmd, limits.memory_bytes, cpu_secs)?;
            Ok(Self::adopt(child))
        }
        #[cfg(windows)]
        {
            let _ = CPU_GRACE_SECS;
            let (child, job) = crate::sandbox_windows::spawn_isolated(cmd, limits.memory_bytes)?;
            Ok(Self {
                child,
                reaped: false,
                job,
            })
        }
        #[cfg(not(any(unix, windows)))]
        {
            // Unsupported OS: wall-clock timeout and input/output caps only.
            let _ = (limits, CPU_GRACE_SECS);
            Ok(Self::adopt(cmd.spawn()?))
        }
    }

    #[cfg(not(windows))]
    pub(crate) fn adopt(child: Child) -> Self {
        Self {
            child,
            reaped: false,
        }
    }

    pub(crate) fn id(&self) -> u32 {
        self.child.id()
    }

    pub(crate) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let status = self.child.try_wait()?;
        self.reaped |= status.is_some();
        Ok(status)
    }

    pub(crate) fn kill_and_reap(&mut self) {
        if self.reaped {
            return;
        }
        #[cfg(windows)]
        self.job.terminate();
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.reaped = true;
    }
}

impl Drop for WorkerProc {
    fn drop(&mut self) {
        self.kill_and_reap();
    }
}
