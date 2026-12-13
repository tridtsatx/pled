//! The commands of the in-process `awk` (`system()`, `print | "cmd"`, `"cmd" | getline`):
//! each one runs in a child shell, as `sh -c 'cmd'` of a real awk would ([`crate::child`]): a
//! fresh shell with this shell's exported variables, working directory and descriptors, under
//! this shell's policy and error report. A command of awk is judged by the same rules as any
//! other command the script runs, once its words are expanded, and its builtins are the
//! in-process utilities (`sort`, `wc`, ...), so pipes and redirections inside it behave as
//! everywhere else in the shell.
//!
//! awk's own thread blocks while a command runs (`system()`, a pipe's `close()`), which is
//! what awk's program order requires; a command that runs beside awk (a pipe) gets a thread
//! of its own that drives the child shell on the shell's runtime.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;

use brush_core::ShellFd;
use brush_core::openfiles::OpenFile;
use pled_harness_coreutils::awk::{Host, Spawned};
use tokio::runtime::Handle;

use crate::Inherited;
use crate::child::{self, Invocation, Source};
use crate::utils::Cancellable;

/// Stack of the thread a command's child shell runs on (virtual until used).
const COMMAND_STACK: usize = 16 << 20;

/// What a command of awk starts with: this shell's state when awk started.
pub(crate) struct ShellHost {
    handle: Handle,
    /// The exported variables, `X=1 awk ...` included.
    env: Vec<(String, String)>,
    cwd: PathBuf,
    /// The descriptors a child shell inherits.
    fds: HashMap<ShellFd, OpenFile>,
    inherited: Inherited,
    /// awk's own streams. Stdout stops as a closed pipe once the run is abandoned.
    stdout: Mutex<Cancellable<Box<dyn Write + Send>>>,
    stderr: Mutex<Box<dyn Write + Send>>,
}

impl ShellHost {
    pub(crate) fn new(
        handle: Handle,
        env: Vec<(String, String)>,
        cwd: PathBuf,
        fds: HashMap<ShellFd, OpenFile>,
        inherited: Inherited,
        stdout: Cancellable<Box<dyn Write + Send>>,
        stderr: Box<dyn Write + Send>,
    ) -> Self {
        Self {
            handle,
            env,
            cwd,
            fds,
            inherited,
            stdout: Mutex::new(stdout),
            stderr: Mutex::new(stderr),
        }
    }

    /// The child shell's descriptors: this shell's, with `stdin` and `stdout` where given.
    fn child_fds(
        &self,
        stdin: Option<OpenFile>,
        stdout: Option<OpenFile>,
    ) -> HashMap<ShellFd, OpenFile> {
        let mut fds = self.fds.clone();
        fds.extend(stdin.map(|file| (0, file)));
        fds.extend(stdout.map(|file| (1, file)));
        fds
    }

    /// A closure that runs `command` to its end and gives its exit status.
    fn runner(
        &self,
        command: &str,
        fds: HashMap<ShellFd, OpenFile>,
    ) -> impl FnOnce() -> u8 + Send + use<> {
        let handle = self.handle.clone();
        let env = self.env.clone();
        let cwd = self.cwd.clone();
        let inherited = self.inherited.clone();
        let stderr = self.fds.get(&2).cloned();
        let invocation = Invocation {
            source: Source::Command(command.to_string()),
            name: "sh".to_string(),
            args: Vec::new(),
            set: Vec::new(),
            shopt_on: Vec::new(),
            shopt_off: Vec::new(),
        };
        move || match handle.block_on(Box::pin(child::run(invocation, env, cwd, fds, inherited))) {
            Ok(status) => status,
            Err(error) => {
                let message = format!("sh: {error}\n");
                match stderr {
                    Some(mut file) => {
                        let _ = file.write_all(message.as_bytes());
                    }
                    None => eprint!("{message}"),
                }
                1
            }
        }
    }

    /// Runs `command` on a thread of its own, beside awk.
    fn start(&self, command: &str, fds: HashMap<ShellFd, OpenFile>) -> std::io::Result<Wait> {
        let run = self.runner(command, fds);
        std::thread::Builder::new()
            .name("awk-command".to_string())
            .stack_size(COMMAND_STACK)
            .spawn(run)
            .map(Wait)
    }
}

/// A running command.
struct Wait(JoinHandle<u8>);

impl Wait {
    fn status(self) -> Box<dyn FnOnce() -> i32 + Send> {
        // A command whose thread panicked failed.
        Box::new(move || self.0.join().map_or(1, i32::from))
    }
}

impl Host for ShellHost {
    fn write_stdout(&self, bytes: &[u8]) -> std::io::Result<()> {
        let mut out = self.stdout.lock().unwrap_or_else(PoisonError::into_inner);
        out.write_all(bytes)?;
        out.flush()
    }

    fn write_stderr(&self, bytes: &[u8]) -> std::io::Result<()> {
        let mut err = self.stderr.lock().unwrap_or_else(PoisonError::into_inner);
        err.write_all(bytes)?;
        err.flush()
    }

    fn run(&self, command: &str) -> std::io::Result<i32> {
        let run = self.runner(command, self.child_fds(None, None));
        Ok(i32::from(run()))
    }

    fn spawn_writer(&self, command: &str) -> std::io::Result<Spawned<Box<dyn Write + Send>>> {
        let (reader, writer) = std::io::pipe()?;
        let fds = self.child_fds(Some(OpenFile::from(reader)), None);
        let wait = self.start(command, fds)?;
        Ok(Spawned {
            stream: Box::new(writer),
            wait: wait.status(),
        })
    }

    fn spawn_reader(&self, command: &str) -> std::io::Result<Spawned<Box<dyn Read + Send>>> {
        let (reader, writer) = std::io::pipe()?;
        let fds = self.child_fds(None, Some(OpenFile::from(writer)));
        let wait = self.start(command, fds)?;
        Ok(Spawned {
            stream: Box::new(reader),
            wait: wait.status(),
        })
    }
}
