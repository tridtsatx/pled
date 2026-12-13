//! Signalling a task's processes: its process group on a natural end, its
//! whole process tree on a kill.
//!
//! Every task is spawned in its own process group, but a descendant may leave
//! it: GNU `timeout` calls `setpgid`, `setsid` starts a session, daemons and
//! test runners do either. A group signal never reaches those, and they keep
//! the task's output pipe open. So a kill (explicit, abandoned foreground,
//! timeout, session close, shutdown, resource guard) goes to the tree:
//!
//! - **Task cgroup** (when the memory cap runs on cgroup v2, see
//!   [`crate::memcgroup`]): the task has its own leaf below its session's
//!   group, and the SIGKILL ends with `cgroup.kill`, which the kernel applies
//!   to every member however far it wandered.
//! - **`/proc` walk** (always on Linux; the only mechanism without a task
//!   cgroup): the descendants are collected from `/proc/<pid>/task/*/children`
//!   *before* the first signal (once the root dies its children are
//!   re-parented away), then the walk is repeated from every known member until
//!   no new one appears (bounded), so a fork racing the signal is caught while
//!   its parent or the root still lives. Without a
//!   task cgroup the root is made a child subreaper between fork and exec (see
//!   `TaskManager::spawn`), so a process orphaned inside the task is adopted by
//!   the root and stays in the walk instead of escaping to init.
//!
//! A member is a (pid, start time) pair and is only ever signalled through a
//! pidfd checked against that start time, so a pid that was freed and reused
//! by an unrelated process is never signalled. Until a kill the member list
//! holds only the root; it holds no descriptors, is capped at [`MAX_MEMBERS`]
//! and goes with the tree when the task ends. Nothing here runs at rest. Kernels before
//! 5.3 (no pidfd) or without `CONFIG_PROC_CHILDREN` get the group signal only;
//! other Unix platforms always do.
//!
//! **Windows** has no group to leave and no tree to walk: the task's Job
//! Object holds every process it started (`job.rs`), and both signals go to
//! it: SIGTERM is Ctrl-Break to the root's process group, SIGKILL
//! `TerminateJobObject`. So the group signal at a natural end also takes what
//! the task started in the background; nothing can be detached from a job.
//!
//! The group id is the root's pid, which is free for reuse once the root is
//! reaped. So the group is only ever signalled while the root is alive or an
//! unreaped zombie: the supervisor watches the root's exit on a pidfd
//! ([`ExitWatch`], one descriptor per running task), signals the group, calls
//! [`ProcessTree::release_group`], and only then reaps. Without pidfd it
//! signals right after the reap, as before.

use std::path::PathBuf;
use std::sync::Mutex;

/// Rounds of "signal what is known, walk again" per kill: enough for forks
/// racing the signal, and a bound for a fork bomb.
#[cfg(target_os = "linux")]
const MAX_ROUNDS: usize = 8;
/// Members remembered per task.
#[cfg(target_os = "linux")]
const MAX_MEMBERS: usize = crate::resources::linux::MAX_TREE_PIDS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Signal {
    Terminate,
    Kill,
}

impl Signal {
    #[cfg(unix)]
    fn number(self) -> i32 {
        match self {
            Self::Terminate => libc::SIGTERM,
            Self::Kill => libc::SIGKILL,
        }
    }
}

/// One process, by identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct Member {
    pid: u32,
    start: u64,
}

#[derive(Debug)]
struct State {
    /// The root first (when it could be identified), then every descendant a
    /// kill walk has seen.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    members: Vec<Member>,
    /// The root's pid, which is also the group id, is still ours: the root is
    /// alive or an unreaped zombie. Cleared before the reap, after which the
    /// number can be recycled and a group signal could reach a stranger's
    /// group. Under the same lock as every group signal, so none can race it.
    group: bool,
}

/// The processes of one task. Shared by the supervisor and the kill paths
/// outside it; the task cgroup, if any, is removed when the last owner drops.
#[derive(Debug)]
pub(crate) struct ProcessTree {
    /// The direct child: pid and process-group id.
    root: Option<u32>,
    /// The task's own cgroup leaf.
    cgroup: Option<PathBuf>,
    /// Windows: the task's Job Object, which holds the whole tree.
    #[cfg(windows)]
    job: Option<std::sync::Arc<crate::job::Job>>,
    state: Mutex<State>,
}

impl ProcessTree {
    /// Call while `root` is still an unreaped child, so its pid is its own.
    pub(crate) fn new(root: Option<u32>, cgroup: Option<PathBuf>) -> Self {
        let members = root.and_then(identify).into_iter().collect();
        Self {
            root,
            cgroup,
            #[cfg(windows)]
            job: None,
            state: Mutex::new(State {
                members,
                group: root.is_some(),
            }),
        }
    }

    /// Windows: the task's processes are the members of `job`.
    #[cfg(windows)]
    pub(crate) fn with_job(mut self, job: std::sync::Arc<crate::job::Job>) -> Self {
        self.job = Some(job);
        self
    }

    #[cfg(windows)]
    pub(crate) fn job(&self) -> Option<&crate::job::Job> {
        self.job.as_deref()
    }

    pub(crate) fn root(&self) -> Option<u32> {
        self.root
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The root is about to be reaped: no group signal after this one.
    pub(crate) fn release_group(&self) {
        self.lock().group = false;
    }

    /// Signal the process group only: the end of a task that exited on its
    /// own, whose background jobs go with it but whose deliberately detached
    /// processes do not.
    pub(crate) fn signal_group(&self, signal: Signal) {
        #[cfg(unix)]
        {
            let state = self.lock();
            if !self.killpg(&state, signal) {
                // Not a group leader, or the group id is no longer ours.
                self.signal_root(&state, signal);
            }
        }
        // Every tree the manager or the oneshot builds has its job.
        #[cfg(windows)]
        match (self.job(), signal) {
            (Some(job), Signal::Terminate) => {
                if let Err(error) = job.interrupt() {
                    // The grace deadline's kill follows.
                    log::debug!("no Ctrl-Break for task {:?}: {error}", self.root);
                }
            }
            (Some(job), Signal::Kill) => job.terminate(),
            (None, Signal::Terminate | Signal::Kill) => {}
        }
    }

    /// Signal every process of the task, wherever it moved. See the module docs.
    pub(crate) fn signal_tree(&self, signal: Signal) {
        #[cfg(target_os = "linux")]
        {
            let mut state = self.lock();
            // Before the first signal: a dead parent's children are re-parented
            // away from the tree.
            collect(&mut state.members);
            // The root, if not a group leader, is `members[0]`.
            self.killpg(&state, signal);
            let mut sent = 0;
            for _ in 0..MAX_ROUNDS {
                for member in &state.members[sent..] {
                    send(*member, signal.number());
                }
                sent = state.members.len();
                collect(&mut state.members);
                if state.members.len() == sent {
                    break;
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        self.signal_group(signal);

        if signal == Signal::Kill
            && let Some(cgroup) = &self.cgroup
            && let Err(error) = std::fs::write(cgroup.join("cgroup.kill"), "1")
        {
            log::debug!("cgroup.kill {}: {error}", cgroup.display());
        }
    }

    /// False when there is no such group, or its id may no longer be ours.
    #[cfg(unix)]
    fn killpg(&self, state: &State, signal: Signal) -> bool {
        if !state.group {
            return false;
        }
        let Some(group) = self.root.and_then(|pid| i32::try_from(pid).ok()) else {
            return false;
        };
        // SAFETY: a plain signal syscall on the group this task leads.
        unsafe { libc::killpg(group, signal.number()) == 0 }
    }

    #[cfg(unix)]
    fn signal_root(&self, state: &State, signal: Signal) {
        #[cfg(target_os = "linux")]
        if let Some(root) = state
            .members
            .first()
            .copied()
            .filter(|member| Some(member.pid) == self.root)
        {
            // By identity: harmless once the pid is someone else's.
            send(root, signal.number());
        }
        #[cfg(not(target_os = "linux"))]
        if state.group
            && let Some(pid) = self.root.and_then(|pid| i32::try_from(pid).ok())
        {
            // SAFETY: a plain signal syscall on our own, unreaped child.
            unsafe {
                libc::kill(pid, signal.number());
            }
        }
    }

    /// Every live process of the task as (pid, start time): the root and what
    /// is below it, walked now into a local list, so what a kill remembers is
    /// untouched. Empty when the root is gone. Linux only: the activity sampler
    /// is the one caller.
    #[cfg(target_os = "linux")]
    pub(crate) fn live_members(&self) -> Vec<(u32, u64)> {
        let mut members: Vec<Member> = self
            .lock()
            .members
            .first()
            .copied()
            .filter(|member| Some(member.pid) == self.root)
            .into_iter()
            .collect();
        collect(&mut members);
        members.iter().map(|m| (m.pid, m.start)).collect()
    }

    /// Watches for the root's exit without reaping it, so the group can still
    /// be signalled safely in between (see [`ExitWatch`]). `None` off Linux or
    /// without pidfd: the caller then signals right after the reap.
    #[cfg(target_os = "linux")]
    pub(crate) fn exit_watch(&self) -> Option<ExitWatch> {
        let root = self
            .lock()
            .members
            .first()
            .copied()
            .filter(|member| Some(member.pid) == self.root)?;
        let pidfd = pin(root)?;
        // SAFETY: `PidFd` owns its descriptor (an `OwnedFd`) and moves into the `AsyncFd`,
        // so the fd stays open and unchanged until the `AsyncFd` drops it.
        unsafe {
            tokio::io::unix::AsyncFd::register_with_interest(pidfd, tokio::io::Interest::READABLE)
        }
        .ok()
        .map(ExitWatch)
    }

    #[cfg(not(target_os = "linux"))]
    pub(crate) fn exit_watch(&self) -> Option<ExitWatch> {
        None
    }
}

/// The root's pidfd: readable once the root has exited, while it is still an
/// unreaped zombie whose pid (and group id) nobody else can be given.
#[cfg(target_os = "linux")]
pub(crate) struct ExitWatch(tokio::io::unix::AsyncFd<pidfd::PidFd>);

#[cfg(not(target_os = "linux"))]
pub(crate) enum ExitWatch {}

impl ExitWatch {
    /// Resolves once the root has exited; an error means it cannot be watched.
    #[cfg(target_os = "linux")]
    pub(crate) async fn exited(&self) -> std::io::Result<()> {
        loop {
            let mut ready = self.0.readable().await?;
            // Readiness may be stale; the kernel's word is the exit itself.
            if self.0.get_ref().exited()? {
                return Ok(());
            }
            ready.clear_ready();
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub(crate) async fn exited(&self) -> std::io::Result<()> {
        match *self {}
    }
}

impl Drop for ProcessTree {
    fn drop(&mut self) {
        // ponytail: one rmdir, which fails while a killed member is still
        // exiting or a detached one lives on; the session's close sweeps what
        // is left (`CgroupV2::session_closed`).
        if let Some(cgroup) = &self.cgroup
            && let Err(error) = std::fs::remove_dir(cgroup)
        {
            log::debug!("task cgroup {} not removed: {error}", cgroup.display());
        }
    }
}

#[cfg(target_os = "linux")]
fn identify(pid: u32) -> Option<Member> {
    stat(pid).map(|stat| Member {
        pid,
        start: stat.start_time,
    })
}

#[cfg(not(target_os = "linux"))]
fn identify(_pid: u32) -> Option<Member> {
    None
}

#[cfg(target_os = "linux")]
fn stat(pid: u32) -> Option<crate::resources::linux::ProcStat> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    crate::resources::linux::parse_proc_stat(&text)
}

/// Add every descendant of every known member, breadth first, up to
/// [`MAX_MEMBERS`].
#[cfg(target_os = "linux")]
fn collect(members: &mut Vec<Member>) {
    let mut seen: std::collections::HashSet<u32> = members.iter().map(|m| m.pid).collect();
    let mut next = 0;
    while next < members.len() && members.len() < MAX_MEMBERS {
        let parent = members[next];
        next += 1;
        for child in children(parent) {
            if members.len() < MAX_MEMBERS && seen.insert(child.pid) {
                members.push(child);
            }
        }
    }
}

/// The live children of `parent`, or nothing when `parent` is gone.
#[cfg(target_os = "linux")]
fn children(parent: Member) -> Vec<Member> {
    let Some(pidfd) = pin(parent) else {
        return Vec::new();
    };
    let Ok(threads) = std::fs::read_dir(format!("/proc/{}/task", parent.pid)) else {
        return Vec::new();
    };
    let mut pids = Vec::new();
    for thread in threads.flatten() {
        if let Ok(text) = std::fs::read_to_string(thread.path().join("children")) {
            pids.extend(
                text.split_whitespace()
                    .filter_map(|pid| pid.parse::<u32>().ok()),
            );
        }
    }
    // Alive (or a zombie) after the read: the pid was its own throughout, so
    // the list is its children and not those of a process that reused it.
    if !pidfd.send(0) {
        return Vec::new();
    }
    pids.into_iter()
        .filter_map(|pid| {
            let stat = stat(pid)?;
            (stat.ppid == parent.pid).then_some(Member {
                pid,
                start: stat.start_time,
            })
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn send(member: Member, number: i32) {
    if let Some(pidfd) = pin(member) {
        pidfd.send(number);
    }
}

/// A pidfd on `member` itself, or `None` when it is gone: its pid is free, or
/// now someone else's (a different start time).
#[cfg(target_os = "linux")]
fn pin(member: Member) -> Option<pidfd::PidFd> {
    let pidfd = pidfd::PidFd::open(member.pid)?;
    (stat(member.pid)?.start_time == member.start).then_some(pidfd)
}

#[cfg(target_os = "linux")]
mod pidfd {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

    pub(crate) struct PidFd(OwnedFd);

    impl AsRawFd for PidFd {
        fn as_raw_fd(&self) -> RawFd {
            self.0.as_raw_fd()
        }
    }

    impl PidFd {
        pub(super) fn open(pid: u32) -> Option<Self> {
            let pid = libc::pid_t::try_from(pid).ok()?;
            // SAFETY: pidfd_open(2) takes a pid and flags and returns a new
            // descriptor or -1; no memory is passed.
            let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
            let fd = i32::try_from(fd).ok().filter(|fd| *fd >= 0)?;
            // SAFETY: `fd` was just returned by the kernel and is owned by
            // nothing else.
            Some(Self(unsafe { OwnedFd::from_raw_fd(fd) }))
        }

        /// `pidfd_send_signal(2)`; signal 0 only checks that the process
        /// exists. True when the kernel accepted it.
        pub(super) fn send(&self, number: i32) -> bool {
            // SAFETY: the descriptor is a valid pidfd for the life of `self`;
            // a null `siginfo` makes this the equivalent of kill(2).
            unsafe {
                libc::syscall(
                    libc::SYS_pidfd_send_signal,
                    self.0.as_raw_fd(),
                    number,
                    std::ptr::null::<libc::siginfo_t>(),
                    0,
                ) == 0
            }
        }

        /// Whether the process has exited (it may still be an unreaped
        /// zombie). Never reaps it. An error: it is not ours to wait on.
        pub(super) fn exited(&self) -> std::io::Result<bool> {
            let fd = libc::id_t::try_from(self.0.as_raw_fd())
                .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
            // SAFETY: an all-zero `siginfo_t` is a valid out-parameter.
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            // SAFETY: a valid pidfd and out pointer; `WNOWAIT` leaves the
            // child to be reaped by its owner.
            let rc = unsafe {
                libc::waitid(
                    libc::P_PIDFD,
                    fd,
                    &mut info,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            };
            if rc != 0 {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY: `waitid` filled `info`; `si_pid` stays 0 while the
            // child has not exited.
            Ok(unsafe { info.si_pid() } != 0)
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "tree_tests.rs"]
mod tree_tests;
