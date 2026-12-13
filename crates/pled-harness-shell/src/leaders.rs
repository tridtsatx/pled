//! A background job's programs on Windows. Each leads a process group of its own in the
//! shell's console, so that `kill` can give it Ctrl-Break, Windows' SIGTERM, and time to
//! end on its own (to clean up, as a program given SIGTERM elsewhere may) before it is
//! terminated.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use brush_core::ExecutionResult;

/// How long a program has to end after Ctrl-Break, before it is terminated.
pub(crate) const STOP_GRACE: Duration = Duration::from_secs(2);
/// How often it is looked at meanwhile.
pub(crate) const STOP_POLL: Duration = Duration::from_millis(20);

/// The status a program that Ctrl-Break ended has (`STATUS_CONTROL_C_EXIT`, which rush-p
/// reports as SIGINT's).
const CTRL_EXIT_STATUS: u8 = 130;

/// The programs running now, for `kill` to find by process ID.
static RUNNING: Mutex<Vec<Arc<Leader>>> = Mutex::new(Vec::new());

/// A background job's program, leading a process group of its own.
pub(crate) struct Leader {
    pid: u32,
    /// The signal it was asked to end for, by number; 0 for none.
    signal: AtomicI32,
    exited: AtomicBool,
}

/// Forgets its program when dropped: it has exited, or the shell no longer waits for it.
pub(crate) struct Registration(Arc<Leader>);

impl Drop for Registration {
    fn drop(&mut self) {
        self.0.exited.store(true, Ordering::Release);
        running().retain(|leader| !Arc::ptr_eq(leader, &self.0));
    }
}

fn running() -> std::sync::MutexGuard<'static, Vec<Arc<Leader>>> {
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The status a program ended for signal `number` has: 128+n.
fn signal_status(number: i32) -> u32 {
    u32::try_from(128 + number).unwrap_or(143)
}

impl Leader {
    /// Registers the program `pid`, which leads a process group of its own; it is known
    /// until the registration is dropped.
    pub(crate) fn start(pid: u32) -> (Arc<Self>, Registration) {
        let leader = Arc::new(Self {
            pid,
            signal: AtomicI32::new(0),
            exited: AtomicBool::new(false),
        });
        running().push(Arc::clone(&leader));
        (Arc::clone(&leader), Registration(leader))
    }

    /// The running program with process ID `pid`, if it is a background job's.
    pub(crate) fn find(pid: u32) -> Option<Arc<Self>> {
        running().iter().find(|leader| leader.pid == pid).cloned()
    }

    pub(crate) fn exited(&self) -> bool {
        self.exited.load(Ordering::Acquire)
    }

    /// Asks the program to end for signal `number`: Ctrl-Break to its group. Whether it
    /// was sent.
    pub(crate) fn ask_to_end(&self, number: i32) -> bool {
        self.signal.store(number, Ordering::Relaxed);
        pled_harness_exec::job::ctrl_break(self.pid).is_ok()
    }

    /// Ends the program for signal `number` as `kill` does: HUP, INT, QUIT and TERM ask it
    /// first ([`Self::ask_to_end`]) and leave it [`STOP_GRACE`] to go before it is
    /// terminated with status 128+n, while `kill` returns at once; KILL terminates it now.
    pub(crate) fn kill(self: &Arc<Self>, number: i32) -> std::io::Result<()> {
        let status = signal_status(number);
        if number != 9
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
            && self.ask_to_end(number)
        {
            let leader = Arc::clone(self);
            runtime.spawn(async move {
                // Polled only while a stop is under way, at most for the grace period.
                let deadline = Instant::now() + STOP_GRACE;
                while !leader.exited() && Instant::now() < deadline {
                    tokio::time::sleep(STOP_POLL).await;
                }
                if !leader.exited() {
                    let _ = pled_harness_exec::job::terminate_process(leader.pid, status);
                }
            });
            return Ok(());
        }
        self.signal.store(number, Ordering::Relaxed);
        pled_harness_exec::job::terminate_process(self.pid, status)
    }

    /// The result to report for the program: one that Ctrl-Break ended after it was asked
    /// to end for a signal ends with that signal's status, 128+n, as it would elsewhere.
    pub(crate) fn result(&self, result: ExecutionResult) -> ExecutionResult {
        let number = self.signal.load(Ordering::Relaxed);
        if number != 0 && u8::from(result.exit_code) == CTRL_EXIT_STATUS {
            ExecutionResult::new(u8::try_from(signal_status(number)).unwrap_or(u8::MAX))
        } else {
            result
        }
    }
}
