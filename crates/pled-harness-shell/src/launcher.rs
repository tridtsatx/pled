//! How external programs start: brush's own launcher, with the Windows fixes first, a
//! shell script run by its `#!` line as a child shell in this process, and the processes of
//! a `timeout` command or a background job kept together so they can be ended together.
//!
//! A background job's processes each lead a process group of their own on Windows, in the
//! shell's console, so that `kill` can send them Ctrl-Break, Windows' SIGTERM, without the
//! shell and the foreground getting it too.

use std::sync::Arc;

use brush_core::extensions::{DefaultProcessLauncher, ProcessLauncher};
use brush_core::processes::{ChildProcess, LaunchRequest};
use brush_core::traps::TrapSignal;

use crate::Inherited;

#[derive(Clone, Default)]
pub(crate) struct Launcher {
    /// Set in the subshell a `timeout` runs its command in.
    scope: Option<Arc<KillScope>>,
    /// What a script it runs as a child shell inherits.
    inherited: Inherited,
}

impl Launcher {
    pub(crate) fn new(inherited: Inherited) -> Self {
        Self {
            scope: None,
            inherited,
        }
    }

    /// This launcher, starting its processes in `scope` too.
    pub(crate) fn within(&self, scope: Arc<KillScope>) -> Self {
        Self {
            scope: Some(scope),
            inherited: self.inherited.clone(),
        }
    }
}

impl ProcessLauncher for Launcher {
    fn spawn(&self, request: LaunchRequest) -> Result<ChildProcess, std::io::Error> {
        #[cfg(windows)]
        let request = windows::fix(request);
        if let Some(child) = crate::script::try_run(&request, &self.inherited) {
            return child;
        }
        match &self.scope {
            Some(scope) => scope.spawn(request),
            None => DefaultProcessLauncher.spawn(request),
        }
    }

    /// On Windows, a scope of the job's own, inside this launcher's: [`Self::stop`] ends
    /// the job's processes and theirs, and nothing else. Elsewhere the shell kills the
    /// job's processes as it drops them, and their children are left, as with bash.
    fn for_background_job(&self) -> Self {
        // Should no Job Object be had, the job's processes still go when the shell drops
        // them (it kills each it started), only without Ctrl-Break first.
        #[cfg(windows)]
        if let Ok(scope) = KillScope::for_job(self) {
            return self.within(scope);
        }
        self.clone()
    }

    fn stop(&self, signal: TrapSignal) -> impl Future<Output = ()> + Send {
        let scope = self.scope.clone();
        async move {
            #[cfg(windows)]
            if let Some(scope) = scope {
                scope.stop(signal).await;
            }
            #[cfg(not(windows))]
            let _ = (scope, signal);
        }
    }
}

/// The processes one command starts, so that its whole tree can be ended at once. On
/// Windows a Job Object nested in the task's (scopes nest too: `timeout 9 timeout 3 x`); on
/// other systems the shell's own children, killed when the command is abandoned.
pub(crate) struct KillScope {
    #[cfg(windows)]
    parent: Option<Arc<KillScope>>,
    #[cfg(windows)]
    job: pled_harness_exec::job::SubtreeJob,
    /// A background job's: its processes lead process groups of their own, listed here
    /// while they run, for [`Self::stop`]'s Ctrl-Break.
    #[cfg(windows)]
    leaders: Option<std::sync::Mutex<Vec<Arc<crate::leaders::Leader>>>>,
}

impl KillScope {
    /// A scope inside `launcher`'s own, if it has one.
    pub(crate) fn new(launcher: &Launcher) -> std::io::Result<Arc<Self>> {
        #[cfg(not(windows))]
        let _ = launcher;
        Ok(Arc::new(Self {
            #[cfg(windows)]
            parent: launcher.scope.clone(),
            #[cfg(windows)]
            job: pled_harness_exec::job::SubtreeJob::new()?,
            #[cfg(windows)]
            leaders: None,
        }))
    }

    /// A background job's scope inside `launcher`'s own, if it has one.
    #[cfg(windows)]
    fn for_job(launcher: &Launcher) -> std::io::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            parent: launcher.scope.clone(),
            job: pled_harness_exec::job::SubtreeJob::new()?,
            leaders: Some(std::sync::Mutex::new(Vec::new())),
        }))
    }

    /// Ends a background job's processes for `signal`, which ended the job's shell: the
    /// signals that ask a process to end (HUP, INT, QUIT, TERM) send Ctrl-Break to each
    /// first and give them [`STOP_GRACE`](crate::leaders::STOP_GRACE) to go, waiting on the
    /// job; then, as for any other signal, every process left ends with status 128+n.
    #[cfg(windows)]
    async fn stop(&self, signal: TrapSignal) {
        use crate::leaders::{STOP_GRACE, STOP_POLL};

        let number = i32::try_from(signal).unwrap_or(15);
        let code = u32::try_from(128 + number).unwrap_or(143);
        if matches!(number, 1 | 2 | 3 | 15) {
            let leaders = self.leaders.as_ref().map(|leaders| {
                leaders
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone()
            });
            let mut sent = false;
            for leader in leaders.unwrap_or_default() {
                sent |= !leader.exited() && leader.ask_to_end(number);
            }
            // Polled only while a stop is under way, at most for the grace period.
            let deadline = std::time::Instant::now() + STOP_GRACE;
            while sent && !self.job.is_empty() && std::time::Instant::now() < deadline {
                tokio::time::sleep(STOP_POLL).await;
            }
        }
        self.job.terminate_with(code);
    }

    /// End every process started in the scope, and theirs.
    pub(crate) fn terminate(&self) {
        #[cfg(windows)]
        self.job.terminate();
    }

    #[cfg(not(windows))]
    fn spawn(&self, mut request: LaunchRequest) -> std::io::Result<ChildProcess> {
        // The command's future is dropped when it times out, and the child with it.
        request.kill_on_drop = true;
        DefaultProcessLauncher.spawn(request)
    }

    /// Started suspended, put in this scope's job and every enclosing one (outermost first,
    /// so each nests in the one around it), then resumed: nothing it starts escapes.
    #[cfg(windows)]
    fn spawn(&self, request: LaunchRequest) -> std::io::Result<ChildProcess> {
        use std::os::windows::process::CommandExt as _;

        const CREATE_SUSPENDED: u32 = 0x0000_0004;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        let process_group = request.process_group;
        let kill_on_drop = request.kill_on_drop;
        let mut command = brush_core::sys::process::compose_std_command(request)?;
        let group = if self.leaders.is_some() {
            CREATE_NEW_PROCESS_GROUP
        } else {
            0
        };
        command.creation_flags(CREATE_SUSPENDED | group);
        let mut command = tokio::process::Command::from(command);
        command.kill_on_drop(kill_on_drop);
        let mut child = command.spawn()?;
        let pid = child.id();
        let placed = self.assign(&child).and_then(|()| {
            let pid =
                pid.ok_or_else(|| std::io::Error::other("the process is gone before it ran"))?;
            pled_harness_exec::job::resume_suspended(pid)
        });
        if let Err(error) = placed {
            // Still suspended: it never ran a line.
            let _ = child.start_kill();
            return Err(error);
        }
        let started = brush_core::sys::process::native_child_process(child, process_group);
        let (Some(leaders), Some(pid)) = (&self.leaders, pid) else {
            return Ok(started);
        };
        // A group leader: `kill` finds it by its process ID, to give it Ctrl-Break first.
        let (leader, registration) = crate::leaders::Leader::start(pid);
        {
            let mut leaders = leaders
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // Those that have ended go: the list holds what the job runs now.
            leaders.retain(|leader| !leader.exited());
            leaders.push(Arc::clone(&leader));
        }
        Ok(started.map_result(move |result| {
            let result = leader.result(result);
            drop(registration);
            result
        }))
    }

    #[cfg(windows)]
    fn assign(&self, child: &tokio::process::Child) -> std::io::Result<()> {
        if let Some(parent) = &self.parent {
            parent.assign(child)?;
        }
        self.job.assign(child)
    }
}

#[cfg(windows)]
mod windows {
    use std::path::PathBuf;

    use brush_core::processes::LaunchRequest;

    use crate::msys::{native_arg, native_program_arg};

    /// MSYS paths in the program and its arguments made native, and the program resolved
    /// through `PATHEXT`: `C:\x\npx` (a shell script beside `npx.cmd`) cannot be started,
    /// `C:\x\npx.cmd` can, and std runs a `.cmd`/`.bat` through `cmd.exe /d /c`.
    pub(super) fn fix(mut request: LaunchRequest) -> LaunchRequest {
        for arg in &mut request.args {
            if let std::borrow::Cow::Owned(native) = native_program_arg(arg) {
                *arg = native;
            }
        }
        let program = request.program.to_string_lossy();
        let program = PathBuf::from(native_arg(&program, false).into_owned());
        let program = if program.is_absolute() {
            program
        } else {
            request.working_dir.join(program)
        };
        if let Some(resolved) = brush_core::sys::fs::resolve_executable(program) {
            request.program = resolved;
        }
        request
    }
}
