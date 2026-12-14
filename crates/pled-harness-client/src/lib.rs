//! Daemon connection for frontends (desktop GUI, `pled run`, `pled sessions`).
//!
//! - [`Client::connect`]: connect to the socket; when it is missing/refused and
//!   `spawn_daemon` is set, run `<exe> serve --detach` and poll the socket (10 ms,
//!   up to 3 s). Sends `Hello`. A daemon of an older build (lower protocol or app
//!   version) is replaced by this build's when idle and kept when busy
//!   ([`daemon_version`]); the outcome rides on `Connected::version_change`. A
//!   protocol that cannot be served is an error.
//! - [`Client::connect_stream`]: the same client over a stream that is not the local
//!   socket (a remote link). A [`Connector`] opens the next stream on a lost connection;
//!   spawning, replacing and version-checking the daemon do not apply.
//! - [`Client::attach`]: bind to a session; the attach is remembered as
//!   `Attach::Resume{session}` for reconnects.
//! - Reconnect: on EOF/error the reader task emits `Disconnected`, retries with
//!   backoff 0.5 s → 8 s (`Reconnecting{attempt}`), re-sends `Hello` + `Attach`, then
//!   emits `Connected` and `Snapshot` (from the `Attached` reply). Pending requests
//!   fail with `ClientError::Disconnected`.
//! - Wire: NDJSON `Envelope` out, `ServerMessage` in; replies matched by id
//!   (`tokio::sync::oneshot`). Client events use a bounded queue: session deltas
//!   are coalesced into one resync marker, while control events are retained or
//!   terminate the stream explicitly.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod connection;
pub mod daemon_ctl;
#[cfg(windows)]
mod daemon_spawn_windows;
pub mod daemon_version;
mod event_queue;
mod lifecycle;
pub mod upload;

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use pled_harness_config::Paths;
use pled_harness_types::{Attach, Event, Reply, Request, SessionId, SessionSnapshot};

pub use connection::{Client, Connector};
pub use daemon_ctl::{DaemonStatus, StopOutcome, daemon_status, spawn_daemon, stop_daemon};
pub use daemon_version::{DaemonOutcome, DaemonVersionChange};
pub use event_queue::EventReceiver;
use event_queue::{EventSink, GlobalEventKey, global_event_key};
use lifecycle::{AttachAttempt, LifecycleState, SnapshotObservation};
pub use upload::UploadedFile;

#[derive(Clone, Debug)]
pub struct ClientOptions {
    pub paths: Paths,
    /// Overrides `paths.socket_path()`.
    pub socket: Option<PathBuf>,
    pub app_version: String,
    /// Local UI or run kind for opt-in daemon reports. Management clients leave it unset.
    pub frontend: Option<pled_harness_types::ClientFrontend>,
    pub spawn_daemon: bool,
    /// Replace a daemon of an older build that is idle with this build's (needs `spawn_daemon`).
    /// Off for a client that must never stop a daemon it did not start (an embedded panel).
    pub replace_outdated_daemon: bool,
    /// Executable used to spawn the daemon (default: `std::env::current_exe()`).
    pub exe: Option<PathBuf>,
    /// `PLED_HOME` of a daemon this client spawns, when `paths` is laid out under one
    /// (`Paths::under`): the daemon reads its state from the environment, not from `paths`.
    /// `None` leaves the environment alone.
    pub daemon_home: Option<PathBuf>,
    /// Request timeout.
    pub request_timeout: std::time::Duration,
}

impl ClientOptions {
    pub fn new(paths: Paths, app_version: impl Into<String>) -> Self {
        Self {
            paths,
            socket: None,
            app_version: app_version.into(),
            frontend: None,
            spawn_daemon: true,
            replace_outdated_daemon: true,
            exe: None,
            daemon_home: None,
            request_timeout: std::time::Duration::from_secs(30),
        }
    }

    pub fn socket_path(&self) -> PathBuf {
        self.socket
            .clone()
            .unwrap_or_else(|| self.paths.socket_path())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientEventContext {
    pub connection_epoch: u64,
    pub session_epoch: u64,
    pub session: Option<SessionId>,
}

impl ClientEventContext {
    pub fn unscoped() -> Self {
        Self {
            connection_epoch: 0,
            session_epoch: 0,
            session: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum ClientEvent {
    Connected {
        context: ClientEventContext,
        daemon_version: String,
        pid: u32,
        /// Set when this connect found a daemon of an older build: replaced, or
        /// kept because it was busy. A frontend shows it once.
        version_change: Option<DaemonVersionChange>,
    },
    Disconnected {
        context: ClientEventContext,
        reason: String,
    },
    Reconnecting {
        context: ClientEventContext,
        attempt: u32,
    },
    AttachFailed {
        context: ClientEventContext,
        attach: Attach,
        reason: String,
    },
    Snapshot {
        context: ClientEventContext,
        snapshot: SessionSnapshot,
    },
    ResyncNeeded {
        context: ClientEventContext,
    },
    Event {
        context: ClientEventContext,
        seq: u64,
        event: Event,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("cannot connect to daemon at {path}: {source}")]
    Connect {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to start daemon: {0}")]
    Spawn(String),
    #[error("protocol mismatch: daemon speaks {daemon}, client {client}")]
    Protocol { daemon: u32, client: u32 },
    /// The daemon runs an older protocol and is busy, so it was not replaced.
    #[error("{0}; this build cannot talk to it until then")]
    OutdatedDaemonBusy(Box<DaemonVersionChange>),
    #[error("disconnected")]
    Disconnected,
    #[error("request belongs to a stale client or session epoch")]
    StaleSession,
    #[error("request sequence cannot contain connection transition: {request}")]
    InvalidSequenceRequest { request: &'static str },
    /// No reply in time to a request on an established connection. A daemon of
    /// an older build that does not know the request never answers it, so the
    /// text names that cause too.
    #[error(
        "request timed out: {0} (no reply from the daemon; if it runs an older build that \
         does not know this request, restart it with `pled daemon stop`)"
    )]
    Timeout(&'static str),
    /// The daemon did not answer a handshake or control exchange (connect,
    /// `Hello`, `daemon_ctl`) in time.
    #[error("daemon did not answer {0} in time")]
    HandshakeTimeout(&'static str),
    #[error("daemon error: {0}")]
    Daemon(String),
    #[error("Fusion: {0:?}")]
    FusionRejected(pled_harness_types::FusionRefusal),
    /// An attach that would open a new session found no model configured
    /// (`Reply::NoModel`).
    #[error("no model configured: set [provider].default or pass --model")]
    NoModel,
    #[error("unexpected reply to {request}: {reply}")]
    UnexpectedReply { request: String, reply: String },
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}

/// Typed helpers over `Client::request` used by every frontend.
pub trait ClientExt {
    fn attached_session(&self) -> Option<SessionId>;
}

// Re-exports for frontends that only need the wire types.
pub use pled_harness_types::{
    Attach as AttachRequest, McpServerInfo, PluginCommandOutcome, PluginInfo, Reply as WireReply,
    Request as WireRequest,
};

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[allow(dead_code)]
fn _assert_types(_: Attach, _: Request, _: Reply) {}
