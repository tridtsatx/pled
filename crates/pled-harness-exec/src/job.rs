//! One Job Object per task: Windows' stand-in for the Unix process group, the
//! `/proc` tree walk and the cgroup memory cap.
//!
//! [`spawn`] creates the task's process suspended, puts it in a fresh job and
//! only then resumes it, so every process the task ever starts is born in the
//! job; breakaway is not allowed, so none can leave it the way a Unix
//! descendant leaves a process group (`setsid`). The job is the task's tree:
//!
//! - **Kill:** `TerminateJobObject`. `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` does
//!   the same when the last handle closes, so a dropped tree never leaks.
//! - **Graceful stop:** Ctrl-Break to the root's process group, Windows'
//!   SIGTERM ([`Job::interrupt`]).
//! - **Memory cap:** `JOB_OBJECT_LIMIT_JOB_MEMORY`, committed memory of the
//!   whole job, armed and raised by [`JobBackend`].
//! - **Members:** `JobObjectBasicProcessIdList`, for the resource guard and
//!   the activity sampler.
//!
//! `JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION` is set too: a crashing task
//! process exits instead of waiting on an error dialog nobody watches.
//!
//! Live task jobs are kept as `Weak` for the two callers that hold only an
//! identifier: a raise names a session, the resource guard a root pid.

use std::io;
use std::os::windows::io::{AsRawHandle, HandleOrInvalid, HandleOrNull, OwnedHandle};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use pled_harness_types::{SessionId, TaskId};
use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, HANDLE, STILL_ACTIVE};
use windows_sys::Win32::System::Console::{
    AttachConsole, CTRL_BREAK_EVENT, FreeConsole, GenerateConsoleCtrlEvent,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_JOB_MEMORY,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JOBOBJECT_BASIC_PROCESS_ID_LIST, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectBasicProcessIdList,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED,
    GetExitCodeProcess, OpenProcess, OpenThread, PROCESS_ACCESS_RIGHTS,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, ResumeThread, THREAD_SUSPEND_RESUME,
    TerminateProcess,
};

use crate::manager::ExecError;
use crate::memcap::{LimitKind, MemoryCeiling};
use crate::memlimit::{LimitBackend, RaiseTarget, SpawnSetup};

mod launch;
pub use launch::{Child, StartEndpoint, TaskEndpoint, launch};

/// Exit code of the processes a kill ends.
const KILLED: u32 = 1;
/// Members listed per job: the same bound as the Linux tree walk.
const MAX_MEMBERS: usize = crate::resources::sampler::MAX_TREE_PIDS;

/// Live task jobs. An ended task's entry goes on the next registration, so the
/// list never outgrows the tasks that ran since.
static TASK_JOBS: Mutex<Vec<Weak<Job>>> = Mutex::new(Vec::new());
/// A process has at most one console: one [`Job::interrupt`] attach at a time.
static CONSOLE: Mutex<()> = Mutex::new(());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The Job Object of one task. Dropping the last owner kills what is left in it.
#[derive(Debug)]
pub struct Job {
    handle: OwnedHandle,
    // Drop after the kill-on-close handle, never while descendants still run.
    _sandbox: Option<pled_harness_sandbox::windows::Lease>,
    /// The task's first process; its pid is also its process group id.
    pub(crate) root: u32,
    /// Set for a task of the manager: the job can be raised and sampled.
    session: Option<SessionId>,
}

/// Start `cmd` as a task in its own job, with `memory_limit` bytes as the job's
/// memory cap. The child gets its own process group and its own (hidden)
/// console, so it shares neither Ctrl events nor console modes with the
/// daemon or a terminal it runs in. A `session` registers the job for raises
/// and the resource guard.
pub(crate) fn spawn(
    cmd: &mut tokio::process::Command,
    memory_limit: Option<u64>,
    below_normal: bool,
    session: Option<&SessionId>,
) -> io::Result<(tokio::process::Child, Arc<Job>)> {
    let handle = create_job(memory_limit)?;

    let priority = if below_normal {
        BELOW_NORMAL_PRIORITY_CLASS
    } else {
        0
    };
    cmd.creation_flags(CREATE_SUSPENDED | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW | priority);
    let mut child = cmd.spawn()?;
    let joined = match child.raw_handle().zip(child.id()) {
        Some((process, pid)) => {
            // SAFETY: both handles are valid: the job is owned above, the
            // process by `child`, which is suspended and not yet waited on.
            if unsafe { AssignProcessToJobObject(handle.as_raw_handle(), process) } == 0 {
                Err(io::Error::last_os_error())
            } else {
                resume_primary_thread(pid).map(|()| pid)
            }
        }
        None => Err(io::Error::other("the task's process is gone before it ran")),
    };
    let root = match joined {
        Ok(pid) => pid,
        Err(error) => {
            // Still suspended: it never ran a line.
            let _ = child.start_kill();
            return Err(error);
        }
    };

    Ok((child, register(handle, root, session, None)))
}

fn create_job(memory_limit: Option<u64>) -> io::Result<OwnedHandle> {
    // SAFETY: null attributes and a null name: an unnamed job, default security.
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    let handle = owned_or_null(raw)?;
    set_limits(&handle, memory_limit)?;
    Ok(handle)
}

fn register(
    handle: OwnedHandle,
    root: u32,
    session: Option<&SessionId>,
    sandbox: Option<pled_harness_sandbox::windows::Lease>,
) -> Arc<Job> {
    let job = Arc::new(Job {
        handle,
        _sandbox: sandbox,
        root,
        session: session.cloned(),
    });
    if job.session.is_some() {
        let mut jobs = lock(&TASK_JOBS);
        jobs.retain(|entry| entry.strong_count() > 0);
        jobs.push(Arc::downgrade(&job));
    }
    job
}

/// Start `cmd` in a job of its own, with no memory cap and at normal priority, for a caller
/// that is not the task manager: a program the daemon drives itself (the loop transports'
/// agent CLIs). It gets the same kill-the-tree and Ctrl-Break guarantees as a task, and the
/// same hidden console and process group, as the module docs describe.
pub fn spawn_tree(
    cmd: &mut tokio::process::Command,
) -> io::Result<(tokio::process::Child, Arc<Job>)> {
    spawn(cmd, None, false, None)
}

impl Job {
    /// End every process in the job.
    pub fn terminate(&self) {
        // SAFETY: a valid job handle; terminating an empty job is fine.
        if unsafe { TerminateJobObject(self.handle.as_raw_handle(), KILLED) } == 0 {
            log::debug!("TerminateJobObject: {}", io::Error::last_os_error());
        }
    }

    /// Ctrl-Break to the task's process group, the graceful step before a
    /// kill. The task runs in a console of its own, so the daemon attaches to
    /// it for the call: through a member of this job, whose handle is held so
    /// its pid cannot be someone else's meanwhile. A daemon that already has a
    /// console (run from a terminal) cannot attach elsewhere, and a process
    /// still starting has no console yet; there, and for a program that
    /// ignores the event, the grace deadline ends the job.
    pub fn interrupt(&self) -> io::Result<()> {
        let members = self.members(0);
        let _console = lock(&CONSOLE);
        let mut failure = io::Error::new(io::ErrorKind::NotFound, "no process left in the job");
        for (pid, _process) in &members {
            // SAFETY: a plain attach by pid; the process is pinned by its handle.
            if unsafe { AttachConsole(*pid) } == 0 {
                failure = io::Error::last_os_error();
                continue;
            }
            // SAFETY: a console event to the group this task leads, in the
            // console just attached; the daemon itself is not in that group.
            let sent = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, self.root) } != 0;
            let error = io::Error::last_os_error();
            // SAFETY: detaches from the console attached above.
            unsafe { FreeConsole() };
            return if sent { Ok(()) } else { Err(error) };
        }
        Err(failure)
    }

    /// Check the kernel-reported pipe peer against this exact job, not its session.
    pub fn contains_pid(&self, pid: u32) -> bool {
        open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION)
            .is_some_and(|process| self.contains(&process))
    }

    fn contains(&self, process: &OwnedHandle) -> bool {
        let mut inside = 0;
        // SAFETY: process and job handles stay live through the query.
        let ok = unsafe {
            IsProcessInJob(
                process.as_raw_handle(),
                self.handle.as_raw_handle(),
                &mut inside,
            )
        };
        ok != 0 && inside != 0
    }

    /// The processes in the job now, each opened with `access` plus query
    /// rights and checked to be in the job (a listed pid may be reused before
    /// the open). At most [`MAX_MEMBERS`].
    pub(crate) fn members(&self, access: PROCESS_ACCESS_RIGHTS) -> Vec<(u32, OwnedHandle)> {
        self.process_ids()
            .into_iter()
            .filter_map(|pid| {
                let process = open_process(pid, access | PROCESS_QUERY_LIMITED_INFORMATION)?;
                self.contains(&process).then_some((pid, process))
            })
            .collect()
    }

    /// The pids of the processes in the job now, a bounded number of them. A pid can be
    /// reused once its process ends; `members` pins each process it lists.
    pub fn process_ids(&self) -> Vec<u32> {
        // `ProcessIdList` follows two u32 counts; the buffer is in its units.
        const HEADER: usize = std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList)
            / std::mem::size_of::<usize>();
        let mut room = 64;
        loop {
            let mut buffer = vec![0usize; HEADER + room];
            // SAFETY: a valid job handle and a writable buffer of the size given.
            let ok = unsafe {
                QueryInformationJobObject(
                    self.handle.as_raw_handle(),
                    JobObjectBasicProcessIdList,
                    buffer.as_mut_ptr().cast(),
                    (buffer.len() * std::mem::size_of::<usize>()) as u32,
                    std::ptr::null_mut(),
                )
            };
            let more = ok == 0
                && io::Error::last_os_error().raw_os_error() == Some(ERROR_MORE_DATA as i32);
            if ok == 0 && !more {
                return Vec::new();
            }
            // SAFETY: the buffer starts with the list's header, filled above.
            let list = unsafe { &*buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() };
            let assigned = list.NumberOfAssignedProcesses as usize;
            if more && room < assigned.min(MAX_MEMBERS) {
                room = assigned.min(MAX_MEMBERS);
                continue;
            }
            let listed = (list.NumberOfProcessIdsInList as usize).min(room);
            return buffer[HEADER..HEADER + listed]
                .iter()
                .map(|pid| *pid as u32)
                .collect();
        }
    }

    /// The memory cap in force, as the kernel reports it.
    #[cfg(test)]
    pub(crate) fn memory_limit(&self) -> Option<u64> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // SAFETY: a valid job handle and a writable struct of the size given.
        let ok = unsafe {
            QueryInformationJobObject(
                self.handle.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                std::ptr::from_mut(&mut limits).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                std::ptr::null_mut(),
            )
        };
        let capped = limits.BasicLimitInformation.LimitFlags & JOB_OBJECT_LIMIT_JOB_MEMORY != 0;
        (ok != 0 && capped).then_some(limits.JobMemoryLimit as u64)
    }
}

/// A Job Object for part of a task: the processes one command starts, and theirs, so
/// that the command's whole tree can end without ending the task (the shell's
/// `timeout`). A process already in a job (the task's) nests this job inside that one,
/// so the task still ends it. Closing it ends nothing: a command's background
/// processes outlive it, as on Unix, until the task ends.
#[derive(Debug)]
pub struct SubtreeJob {
    handle: OwnedHandle,
}

impl SubtreeJob {
    /// An empty job.
    pub fn new() -> io::Result<Self> {
        // SAFETY: null attributes and a null name: an unnamed job, default security.
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        Ok(Self {
            handle: owned_or_null(raw)?,
        })
    }

    /// Put `child`, started with `CREATE_SUSPENDED` and not yet resumed, in the job:
    /// everything it starts is then born in it. Resume it with [`resume_suspended`].
    pub fn assign(&self, child: &tokio::process::Child) -> io::Result<()> {
        let process = child
            .raw_handle()
            .ok_or_else(|| io::Error::other("the process is gone before it ran"))?;
        // SAFETY: a valid job handle, and the handle of a live process `child` owns.
        if unsafe { AssignProcessToJobObject(self.handle.as_raw_handle(), process) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// End every process in the job.
    pub fn terminate(&self) {
        self.terminate_with(KILLED);
    }

    /// End every process in the job, each with exit code `code` (the shell's `kill`
    /// gives 128 plus the signal's number).
    pub fn terminate_with(&self, code: u32) {
        // SAFETY: a valid job handle; terminating an empty job is fine.
        if unsafe { TerminateJobObject(self.handle.as_raw_handle(), code) } == 0 {
            log::debug!("TerminateJobObject: {}", io::Error::last_os_error());
        }
    }

    /// Whether no process is left in the job.
    pub fn is_empty(&self) -> bool {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: a valid job handle and a writable struct of the size given.
        let ok = unsafe {
            QueryInformationJobObject(
                self.handle.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                std::ptr::from_mut(&mut info).cast(),
                std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                std::ptr::null_mut(),
            )
        };
        ok != 0 && info.ActiveProcesses == 0
    }
}

/// Ctrl-Break to process group `group` in this process's console: the graceful stop of a
/// process started with `CREATE_NEW_PROCESS_GROUP` (it leads that group) by a process that
/// shares its console, as the embedded shell's background jobs do.
pub fn ctrl_break(group: u32) -> io::Result<()> {
    // SAFETY: a console event to a group this process does not belong to.
    if unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, group) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// End process `pid` with exit code `code`.
pub fn terminate_process(pid: u32, code: u32) -> io::Result<()> {
    // SAFETY: a plain access-rights open of a process id.
    let process = owned_or_null(unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) })?;
    // SAFETY: a valid process handle with PROCESS_TERMINATE.
    if unsafe { TerminateProcess(process.as_raw_handle(), code) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Whether process `pid` is running; an error if there is no process `pid` to look at
/// (`ERROR_INVALID_PARAMETER`) or it is not ours to look at (`ERROR_ACCESS_DENIED`).
pub fn process_running(pid: u32) -> io::Result<bool> {
    // SAFETY: a plain access-rights open of a process id.
    let process = owned_or_null(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) })?;
    let mut code = 0u32;
    // SAFETY: a valid process handle with query rights and a writable u32.
    if unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(code == STILL_ACTIVE as u32)
}

/// Resume process `pid`, started with `CREATE_SUSPENDED` (see [`SubtreeJob::assign`]).
pub fn resume_suspended(pid: u32) -> io::Result<()> {
    resume_primary_thread(pid)
}

/// The job of the running task whose root is `pid`.
pub(crate) fn task_job(pid: u32) -> Option<Arc<Job>> {
    // Newest first: an ended task's root pid may have been given to a new one.
    lock(&TASK_JOBS)
        .iter()
        .rev()
        .filter_map(Weak::upgrade)
        .find(|job| job.root == pid)
}

/// Windows' memory cap: the task job's `JOB_OBJECT_LIMIT_JOB_MEMORY`. Each task
/// is capped at the session's share on its own (cgroup v2 caps the session's
/// tasks together); a raise moves every running task of the session.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct JobBackend;

impl LimitBackend for JobBackend {
    fn kind(&self) -> LimitKind {
        LimitKind::Job
    }

    fn apply_at_spawn(
        &self,
        _session: &SessionId,
        _task: &TaskId,
        ceiling: &MemoryCeiling,
    ) -> Result<SpawnSetup, ExecError> {
        Ok(SpawnSetup::JobMemory {
            bytes: ceiling.bytes,
        })
    }

    fn raise(&self, target: &RaiseTarget) -> Result<(), ExecError> {
        let jobs: Vec<Arc<Job>> = lock(&TASK_JOBS)
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|job| job.session.as_ref() == Some(&target.session))
            .collect();
        if jobs.is_empty() {
            return Err(ExecError::MemoryLimit(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no running task of session {}", target.session),
            )));
        }
        for job in jobs {
            set_limits(&job.handle, Some(target.bytes)).map_err(ExecError::MemoryLimit)?;
        }
        Ok(())
    }
}

/// `pid` opened with `access`, or `None` when it is gone or not ours to open.
fn open_process(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Option<OwnedHandle> {
    // SAFETY: a plain access-rights open of a process id.
    owned_or_null(unsafe { OpenProcess(access, 0, pid) }).ok()
}

fn owned_or_null(raw: HANDLE) -> io::Result<OwnedHandle> {
    // SAFETY: `raw` was just returned by a Win32 call that yields a new handle
    // or null, and nothing else owns it.
    OwnedHandle::try_from(unsafe { HandleOrNull::from_raw_handle(raw) })
        .map_err(|_| io::Error::last_os_error())
}

/// Every limit is rewritten on each call: kill on close, no error dialogs, and
/// the memory cap when there is one.
fn set_limits(job: &OwnedHandle, memory_limit: Option<u64>) -> io::Result<()> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    if let Some(bytes) = memory_limit {
        limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_JOB_MEMORY;
        limits.JobMemoryLimit = usize::try_from(bytes).unwrap_or(usize::MAX);
    }
    // SAFETY: a valid job handle and an initialised struct of the size given.
    let ok = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Resume the only thread of a process created suspended. Neither std nor
/// tokio hands out the thread handle `CreateProcessW` returned, so the thread
/// is found in a Toolhelp snapshot by its owner's pid.
fn resume_primary_thread(pid: u32) -> io::Result<()> {
    // SAFETY: a snapshot of every thread; the pid argument is ignored for it.
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    // SAFETY: a new handle or INVALID_HANDLE_VALUE, owned by nothing else.
    let snapshot = OwnedHandle::try_from(unsafe { HandleOrInvalid::from_raw_handle(raw) })
        .map_err(|_| io::Error::last_os_error())?;
    let mut entry = THREADENTRY32 {
        dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    // SAFETY: a valid snapshot and an entry that carries its own size.
    let mut more = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == pid {
            // SAFETY: a plain access-rights open of a thread id.
            let thread =
                owned_or_null(unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) })?;
            // SAFETY: a valid thread handle with THREAD_SUSPEND_RESUME.
            if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
                return Err(io::Error::last_os_error());
            }
            return Ok(());
        }
        // SAFETY: as above; false once the snapshot is exhausted.
        more = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) } != 0;
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("no thread of process {pid} to resume"),
    ))
}

#[cfg(test)]
#[path = "job_tests.rs"]
mod job_tests;
