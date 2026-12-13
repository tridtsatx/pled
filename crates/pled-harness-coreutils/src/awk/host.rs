//! How awk starts commands: `system()`, `print | "cmd"` and `"cmd" | getline`.
//!
//! This crate never starts a process itself. The shell that runs awk installs a [`Host`] on
//! the utility's thread ([`with_host`]); awk then runs every command through it, so a command
//! is whatever the shell makes of the line (its builtins, its policy, its limits). Without a
//! host awk keeps refusing commands with an error.

use std::cell::RefCell;
use std::io::{Read, Write};
use std::sync::Arc;

/// A command awk started: the stream awk uses and the way to wait for its exit status.
pub struct Spawned<S> {
    /// For `print | "cmd"` the command's standard input, for `"cmd" | getline` its standard
    /// output. Dropping it ends the stream.
    pub stream: S,
    /// Blocks until the command ends; its exit status. Called after `stream` is dropped.
    pub wait: Box<dyn FnOnce() -> i32 + Send>,
}

/// What awk needs from the shell around it.
pub trait Host: Send + Sync {
    /// Writes awk's own standard output. awk holds its output back like stdio does and hands
    /// it over at the points where gawk flushes (before a command runs, at `fflush()`, at
    /// `close()`, at exit), so output stays in order with what the commands write themselves.
    fn write_stdout(&self, bytes: &[u8]) -> std::io::Result<()>;

    /// Writes awk's own standard error (`print > "/dev/stderr"`), at once.
    fn write_stderr(&self, bytes: &[u8]) -> std::io::Result<()>;

    /// `system(command)`: runs `command` as `sh -c` would and waits; its exit status. Its
    /// standard output and error are awk's.
    fn run(&self, command: &str) -> std::io::Result<i32>;

    /// Starts `command` for `print | "command"`: its standard output and error are awk's.
    fn spawn_writer(&self, command: &str) -> std::io::Result<Spawned<Box<dyn Write + Send>>>;

    /// Starts `command` for `"command" | getline`: its standard error is awk's.
    fn spawn_reader(&self, command: &str) -> std::io::Result<Spawned<Box<dyn Read + Send>>>;
}

thread_local! {
    static HOST: RefCell<Option<Arc<dyn Host>>> = const { RefCell::new(None) };
}

/// Runs `f` with `host` starting the commands of every awk run on this thread.
pub fn with_host<R>(host: Arc<dyn Host>, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Arc<dyn Host>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = self.0.take();
            HOST.with(|cell| *cell.borrow_mut() = previous);
        }
    }
    let previous = HOST.with(|cell| cell.borrow_mut().replace(host));
    let _restore = Restore(previous);
    f()
}

/// The host of this thread, if one is installed.
pub(super) fn current() -> Option<Arc<dyn Host>> {
    HOST.with(|cell| cell.borrow().clone())
}
