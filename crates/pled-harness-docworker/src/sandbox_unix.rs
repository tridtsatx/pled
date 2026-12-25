//! Unix worker isolation, applied between `fork` and `exec`: no core dump, a CPU-time
//! ceiling (`RLIMIT_CPU`), a virtual address-space ceiling (`RLIMIT_AS`), and on Linux
//! and Android death with the parent (`PR_SET_PDEATHSIG`). macOS has no parent-death signal
//! and does not enforce `RLIMIT_AS` for `mmap`; there the parent's resident-memory poll
//! and the CPU ceiling stand in.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};

#[cfg(all(target_os = "linux", target_env = "gnu"))]
type Resource = libc::__rlimit_resource_t;
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
type Resource = libc::c_int;

/// Spawn `cmd` with the limits applied in the child between `fork` and `exec`:
/// `RLIMIT_AS` = `memory_bytes`, `RLIMIT_CPU` = `cpu_secs` (SIGKILL one second later),
/// `RLIMIT_CORE` = 0 (an aborted hostile worker must not leave a core file as big as its
/// address space), and on Linux a SIGKILL when the spawning thread's process dies.
///
/// Each limit is clamped to any lower existing hard limit so spawning inside an
/// already-constrained container never fails with `EPERM`.
///
/// On Linux a failed `setrlimit` fails the spawn loudly. On macOS, Darwin's Mach VM
/// / dyld can reject tight `RLIMIT_AS` with `EINVAL`; when `EINVAL` occurs on non-Linux
/// Unix, the worker still runs under the parent's wall-clock timeout, resident-memory poll
/// and output cap.
pub(crate) fn spawn_isolated(
    cmd: &mut Command,
    memory_bytes: u64,
    cpu_secs: u64,
) -> io::Result<Child> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let parent = std::process::id() as libc::pid_t;
    // SAFETY: The closure runs in the child between fork and exec and makes only
    // async-signal-safe syscalls (`getrlimit`, `setrlimit`, `prctl`, `getppid`) with zero
    // heap allocation or locking.
    unsafe {
        cmd.pre_exec(move || {
            apply_rlimit(libc::RLIMIT_CORE, 0)?;
            apply_rlimit_cpu(cpu_secs)?;
            apply_rlimit_as(memory_bytes)?;
            #[cfg(any(target_os = "linux", target_os = "android"))]
            die_with_parent(parent)?;
            Ok(())
        });
    }
    cmd.spawn()
}

/// Stop SIGPIPE from being delivered to the calling thread, so a write to a pipe whose
/// reader exited returns `EPIPE` instead of killing the process, whatever the process-wide
/// SIGPIPE disposition is. The pending signal dies with the thread.
pub(crate) fn block_sigpipe_on_this_thread() {
    // SAFETY: `set` is valid storage the libc calls initialise; `pthread_sigmask` only
    // changes the calling thread's mask.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGPIPE);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn die_with_parent(parent: libc::pid_t) -> io::Result<()> {
    // SAFETY: bare `prctl` syscall with an integer signal number.
    if unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // The parent may have exited between `fork` and the `prctl`: its death was missed.
    // SAFETY: `getppid` has no preconditions.
    if unsafe { libc::getppid() } != parent {
        return Err(io::Error::other(
            "parent exited while the worker was starting",
        ));
    }
    Ok(())
}

fn apply_rlimit_cpu(cpu_secs: u64) -> io::Result<()> {
    let soft = cpu_secs.max(1);
    // The soft limit sends SIGXCPU; a second later the hard limit sends SIGKILL.
    clamped_rlimit(libc::RLIMIT_CPU, soft, soft.saturating_add(1))
}

fn apply_rlimit_as(memory_bytes: u64) -> io::Result<()> {
    match apply_rlimit(libc::RLIMIT_AS, memory_bytes) {
        #[cfg(not(target_os = "linux"))]
        Err(err) if err.raw_os_error() == Some(libc::EINVAL) => Ok(()),
        other => other,
    }
}

fn apply_rlimit(resource: Resource, bytes: u64) -> io::Result<()> {
    clamped_rlimit(resource, bytes, bytes)
}

fn clamped_rlimit(resource: Resource, soft: u64, hard: u64) -> io::Result<()> {
    let mut cur = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `cur` is valid writable storage for `getrlimit`.
    if unsafe { libc::getrlimit(resource, &mut cur) } != 0 {
        return Err(io::Error::last_os_error());
    }

    let desired_hard = hard as libc::rlim_t;
    let new_max = if cur.rlim_max == libc::RLIM_INFINITY {
        desired_hard
    } else {
        cur.rlim_max.min(desired_hard)
    };
    let next = libc::rlimit {
        rlim_cur: (soft as libc::rlim_t).min(new_max),
        rlim_max: new_max,
    };

    // SAFETY: `next` is fully initialised; `setrlimit` is a bare async-signal-safe syscall.
    if unsafe { libc::setrlimit(resource, &next) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
