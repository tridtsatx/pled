//! Windows worker isolation: one Job Object per document worker process with
//! `JOB_OBJECT_LIMIT_JOB_MEMORY` (committed memory cap),
//! `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` (no orphaned worker if the parent dies or drops it),
//! and `JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION` (no modal crash dialog). A write to a
//! closed pipe is an error here, never a signal, and the job's commit cap replaces the
//! resident-memory poll.
//!
//! Mirrors the Job Object setup in `crates/pled-harness-exec/src/job.rs` without pulling
//! `tokio` or the task manager into `pled-harness-docworker`.

use std::io;
use std::os::windows::io::{AsRawHandle, HandleOrInvalid, HandleOrNull, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
};

/// Owns the Windows Job Object for a single document worker child.
/// Dropping it closes the handle, which kills any surviving process via
/// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
pub(crate) struct WorkerJob {
    handle: OwnedHandle,
}

impl WorkerJob {
    pub(crate) fn terminate(&self) {
        // SAFETY: `self.handle` is an owned valid job handle.
        unsafe {
            TerminateJobObject(self.handle.as_raw_handle(), 1);
        }
    }
}

pub(crate) fn spawn_isolated(
    cmd: &mut Command,
    memory_bytes: u64,
) -> io::Result<(Child, WorkerJob)> {
    // SAFETY: null security attributes and null name create an anonymous job object.
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    let handle = owned_or_null(raw)?;

    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
        | JOB_OBJECT_LIMIT_JOB_MEMORY;
    limits.JobMemoryLimit = usize::try_from(memory_bytes).unwrap_or(usize::MAX);

    // SAFETY: valid job handle and properly initialised struct with matching byte length.
    let ok = unsafe {
        SetInformationJobObject(
            handle.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }

    cmd.creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
    let mut child = cmd.spawn()?;
    let pid = child.id();

    // SAFETY: both handles are valid (`handle` owned above, `child` still live/suspended).
    let assigned =
        unsafe { AssignProcessToJobObject(handle.as_raw_handle(), child.as_raw_handle()) };
    if assigned == 0 {
        let err = io::Error::last_os_error();
        let _ = child.kill();
        let _ = child.wait();
        return Err(err);
    }

    if let Err(err) = resume_primary_thread(pid) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(err);
    }

    Ok((child, WorkerJob { handle }))
}

fn owned_or_null(raw: HANDLE) -> io::Result<OwnedHandle> {
    // SAFETY: `raw` was returned by a Win32 call yielding a fresh handle or null.
    OwnedHandle::try_from(unsafe { HandleOrNull::from_raw_handle(raw) })
        .map_err(|_| io::Error::last_os_error())
}

fn resume_primary_thread(pid: u32) -> io::Result<()> {
    // SAFETY: snapshot of system threads.
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    // SAFETY: fresh handle or INVALID_HANDLE_VALUE owned only here.
    let snapshot = OwnedHandle::try_from(unsafe { HandleOrInvalid::from_raw_handle(raw) })
        .map_err(|_| io::Error::last_os_error())?;
    let mut entry = THREADENTRY32 {
        dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    // SAFETY: valid snapshot and sized `THREADENTRY32`.
    let mut more = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == pid {
            // SAFETY: open thread with suspend/resume rights.
            let thread =
                owned_or_null(unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) })?;
            // SAFETY: valid thread handle.
            if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
                return Err(io::Error::last_os_error());
            }
            return Ok(());
        }
        // SAFETY: valid snapshot and sized `THREADENTRY32`.
        more = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) } != 0;
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("no thread of process {pid} to resume"),
    ))
}
