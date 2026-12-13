//! Process shutdown signals.
//!
//! The caller picks which [`ShutdownReason`]s it handles; the others keep their default
//! disposition, exactly as with raw `tokio::signal::unix`. Registration is a separate step
//! from waiting so a caller can install the handlers early (before it prints a pairing code,
//! say) and see a registration failure up front.
//!
//! | reason      | Unix      | Windows                                    |
//! |-------------|-----------|--------------------------------------------|
//! | `Interrupt` | `SIGINT`  | Ctrl-C and Ctrl-Break                      |
//! | `Terminate` | `SIGTERM` | logoff / system shutdown (`WM_ENDSESSION`) |
//! | `Hangup`    | `SIGHUP`  | console window closed                      |

use std::fmt;
use std::io;
use std::task::{Context, Poll};

/// Why the process was asked to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownReason {
    Interrupt,
    Terminate,
    Hangup,
}

impl fmt::Display for ShutdownReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Interrupt => "interrupt",
            Self::Terminate => "terminate",
            Self::Hangup => "hangup",
        })
    }
}

type Poller = Box<dyn FnMut(&mut Context<'_>) -> Poll<Option<()>> + Send>;

/// Installed shutdown-signal handlers. Dropping it does not restore the default
/// disposition (tokio keeps the OS handler), it only stops delivering to this value.
pub struct ShutdownSignals {
    sources: Vec<(ShutdownReason, Poller)>,
}

impl ShutdownSignals {
    /// Installs handlers for `reasons`. An empty slice yields a value that never fires.
    pub fn install(reasons: &[ShutdownReason]) -> io::Result<Self> {
        let mut sources = Vec::new();
        for &reason in reasons {
            platform::install(reason, &mut sources)?;
        }
        Ok(Self { sources })
    }

    /// Resolves when any installed signal arrives. Cancel-safe.
    pub async fn recv(&mut self) -> ShutdownReason {
        std::future::poll_fn(|cx| {
            for (reason, poll) in &mut self.sources {
                if let Poll::Ready(Some(())) = poll(cx) {
                    return Poll::Ready(*reason);
                }
            }
            Poll::Pending
        })
        .await
    }
}

#[cfg(unix)]
mod platform {
    use super::*;
    use tokio::signal::unix::{SignalKind, signal};

    pub(super) fn install(
        reason: ShutdownReason,
        sources: &mut Vec<(ShutdownReason, Poller)>,
    ) -> io::Result<()> {
        let kind = match reason {
            ShutdownReason::Interrupt => SignalKind::interrupt(),
            ShutdownReason::Terminate => SignalKind::terminate(),
            ShutdownReason::Hangup => SignalKind::hangup(),
        };
        let mut stream = signal(kind)?;
        sources.push((reason, Box::new(move |cx| stream.poll_recv(cx))));
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close};

    pub(super) fn install(
        reason: ShutdownReason,
        sources: &mut Vec<(ShutdownReason, Poller)>,
    ) -> io::Result<()> {
        match reason {
            ShutdownReason::Interrupt => {
                let mut c = ctrl_c()?;
                let mut brk = ctrl_break()?;
                sources.push((reason, Box::new(move |cx| c.poll_recv(cx))));
                sources.push((reason, Box::new(move |cx| brk.poll_recv(cx))));
            }
            // Not `ctrl_shutdown`/`ctrl_logoff`: Windows does not send those to a process
            // that loaded user32, and this crate links it (see `session_end`).
            ShutdownReason::Terminate => {
                let mut session_end = crate::session_end::subscribe()?;
                sources.push((reason, Box::new(move |cx| session_end.poll_recv(cx))));
            }
            ShutdownReason::Hangup => {
                let mut stream = ctrl_close()?;
                sources.push((reason, Box::new(move |cx| stream.poll_recv(cx))));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "signal_tests.rs"]
mod signal_tests;
