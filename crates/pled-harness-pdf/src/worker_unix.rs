//! Unix worker isolation: cap the child's virtual address space with
//! `setrlimit(RLIMIT_AS)` between `fork` and `exec`.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};

/// Spawn `cmd` with an `RLIMIT_AS` ceiling of `memory_bytes` applied in the child
/// between `fork` and `exec`.
///
/// The limit is clamped to any lower existing hard limit so spawning inside an
/// already-constrained container never fails with `EPERM`.
///
/// On Linux a failed `setrlimit` fails the spawn loudly. On macOS, Darwin's Mach VM
/// / dyld can reject tight `RLIMIT_AS` with `EINVAL`; when `EINVAL` occurs on non-Linux
/// Unix, the worker still runs under the parent's wall-clock timeout and output cap.
pub(crate) fn spawn_isolated(cmd: &mut Command, memory_bytes: u64) -> io::Result<Child> {
    // SAFETY: The closure runs in the child between fork and exec and makes only two
    // async-signal-safe syscalls (`getrlimit`, `setrlimit`) with zero heap allocation
    // or locking.
    unsafe {
        cmd.pre_exec(move || apply_rlimit_as(memory_bytes));
    }
    cmd.spawn()
}

fn apply_rlimit_as(memory_bytes: u64) -> io::Result<()> {
    let mut cur = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `cur` is valid writable storage for `getrlimit`.
    if unsafe { libc::getrlimit(libc::RLIMIT_AS, &mut cur) } != 0 {
        return Err(io::Error::last_os_error());
    }

    let desired = memory_bytes as libc::rlim_t;
    let new_max = if cur.rlim_max == libc::RLIM_INFINITY {
        desired
    } else {
        cur.rlim_max.min(desired)
    };
    let new_cur = new_max.min(desired);
    let next = libc::rlimit {
        rlim_cur: new_cur,
        rlim_max: new_max,
    };

    // SAFETY: `next` is fully initialised; `setrlimit` is a bare async-signal-safe syscall.
    if unsafe { libc::setrlimit(libc::RLIMIT_AS, &next) } != 0 {
        let err = io::Error::last_os_error();
        #[cfg(not(target_os = "linux"))]
        if err.raw_os_error() == Some(libc::EINVAL) {
            return Ok(());
        }
        return Err(err);
    }
    Ok(())
}
