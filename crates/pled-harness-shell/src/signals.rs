//! Signals on Windows, which has none, for the parts that reach past the shell (rush-p
//! handles a script's own signals itself: `kill $$`, `kill $!`, traps):
//!
//! - `kill PID` of a process that isn't the shell's own (`Signaler`). A background job's
//!   program (`prog &`, `kill $!`) leads a process group of its own in the shell's console:
//!   a signal that asks it to end (HUP, INT, QUIT, TERM) gives it Ctrl-Break and a grace
//!   period to end on its own before it is terminated with status 128+n
//!   (`crate::leaders`). Any other process is in another group, with no Ctrl-Break to give
//!   it: those signals end it at once, with 128+n. KILL ends either at once. `kill -0`
//!   checks that it runs. Any other signal is refused (`Operation not supported`): Windows
//!   cannot deliver it.
//! - The console's Ctrl-Break, the task runner's graceful stop, reaches the shell as TERM
//!   and Ctrl-C as INT (`forward_console_events`): their traps run, or the shell ends with
//!   128+n after its `EXIT` trap. The worker's own process group has Ctrl-C disabled
//!   (`CREATE_NEW_PROCESS_GROUP`), so in practice it is Ctrl-Break.
//!
//! Elsewhere the platform's signals do all of it.

use brush_core::extensions::ProcessSignaler;

/// [`ProcessSignaler`] for the embedded shell.
#[derive(Clone, Default)]
pub(crate) struct Signaler;

impl ProcessSignaler for Signaler {
    #[cfg(windows)]
    fn signal_process(
        &self,
        pid: i32,
        signal: brush_core::traps::TrapSignal,
    ) -> Result<(), brush_core::Error> {
        let number = i32::try_from(signal)
            .map_err(|_| brush_core::ErrorKind::InvalidSignal(signal.to_string()))?;
        let pid = windows_pid(pid)?;
        // A background job's program: Ctrl-Break first, as SIGTERM elsewhere.
        if let Some(leader) = crate::leaders::Leader::find(pid)
            && matches!(number, 1 | 2 | 3 | 9 | 15)
        {
            return leader.kill(number).map_err(os_error);
        }
        match number {
            1 | 2 | 3 | 9 | 15 => {
                let code = u32::try_from(128 + number).unwrap_or(143);
                pled_harness_exec::job::terminate_process(pid, code).map_err(os_error)
            }
            _ => Err(brush_core::ErrorKind::NotSupportedOnThisPlatform(
                "signals other than HUP, INT, QUIT, KILL and TERM to a Windows process",
            )
            .into()),
        }
    }

    #[cfg(windows)]
    fn check_process(&self, pid: i32) -> Result<(), brush_core::Error> {
        match pled_harness_exec::job::process_running(windows_pid(pid)?) {
            Ok(true) => Ok(()),
            Ok(false) => Err(brush_core::ErrorKind::NoSuchProcess.into()),
            Err(error) => Err(os_error(error)),
        }
    }
}

/// A process ID as Windows has them; a negative one (a Unix process group) names none.
#[cfg(windows)]
fn windows_pid(pid: i32) -> Result<u32, brush_core::Error> {
    u32::try_from(pid).map_err(|_| brush_core::ErrorKind::NoSuchProcess.into())
}

/// Why a process could not be opened or ended, as `kill` reports it.
#[cfg(windows)]
fn os_error(error: std::io::Error) -> brush_core::Error {
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_INVALID_PARAMETER: i32 = 87;
    match error.raw_os_error() {
        Some(ERROR_INVALID_PARAMETER) => brush_core::ErrorKind::NoSuchProcess.into(),
        Some(ERROR_ACCESS_DENIED) => brush_core::ErrorKind::PermissionDenied.into(),
        _ => brush_core::Error::from(error),
    }
}

/// Passes the console's Ctrl events on to the shell as signals until the returned guard is
/// dropped. `None` if the console's events cannot be listened to (no console).
#[cfg(windows)]
pub(crate) fn forward_console_events(
    target: std::sync::Arc<brush_core::signals::SignalTarget>,
) -> Option<ForwardGuard> {
    use brush_core::sys::signal::Signal;
    use tokio::signal::windows::{ctrl_break, ctrl_c};

    let mut interrupt = ctrl_c().ok()?;
    let mut terminate = ctrl_break().ok()?;
    let task = tokio::spawn(async move {
        loop {
            let signal = tokio::select! {
                Some(()) = interrupt.recv() => Signal::SIGINT,
                Some(()) = terminate.recv() => Signal::SIGTERM,
                else => break,
            };
            // Neither can be refused: both end the shell or run its trap.
            let _ = target.send(signal);
        }
    });
    Some(ForwardGuard(task))
}

/// Stops passing console events on when dropped.
#[cfg(windows)]
pub(crate) struct ForwardGuard(tokio::task::JoinHandle<()>);

#[cfg(windows)]
impl Drop for ForwardGuard {
    fn drop(&mut self) {
        self.0.abort();
    }
}
