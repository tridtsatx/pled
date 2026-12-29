//! Transport errors.

/// Why a transport call failed.
#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    /// The CLI binary is missing; the string says what to install.
    #[error("{0}")]
    NotInstalled(String),
    /// The CLI is installed but not signed in; the string says what to run.
    #[error("{0}")]
    NotSignedIn(String),
    #[error("failed to start {command}: {source}")]
    Spawn {
        command: String,
        #[source]
        source: std::io::Error,
    },
    /// Windows: `command` is a `.cmd`/`.bat` launcher and one of the arguments cannot be
    /// passed through `cmd.exe` safely, so it was not started.
    #[error(
        "failed to start {command}: it is a .cmd/.bat launcher and Windows cannot pass it every \
         argument safely ({reason}); point the command at the program itself (for example \
         claude.exe) instead of the launcher"
    )]
    BatchArguments { command: String, reason: String },
    /// The CLI spoke something we could not parse or did not expect.
    #[error("protocol error: {0}")]
    Protocol(String),
    /// The CLI exited mid-session. `stderr_tail` is capped (≤ 2 KB).
    #[error("{command} exited ({status}): {stderr_tail}")]
    Exited {
        command: String,
        status: String,
        stderr_tail: String,
    },
    /// The CLI reported a model/turn error (rate limit, auth expired, …).
    #[error("{0}")]
    Remote(String),
    /// The external CLI no longer knows the persisted session id (e.g. ACP `-32002`).
    #[error("external session not found: {0}")]
    SessionNotFound(String),
    /// The operation is not supported by this CLI (caller falls back).
    #[error("not supported: {0}")]
    Unsupported(&'static str),
    #[error("cancelled")]
    Cancelled,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
