//! Daemon lifecycle helpers used by `pled daemon status|stop`, by autospawn and
//! by the replacement of an older daemon build on connect.
//!
//! Everything here runs over a short-lived control connection that speaks the
//! daemon's protocol, not ours: `Hello`, `Ping`, `Shutdown`, `ShutdownIfIdle` and
//! `RuntimeStats` keep their wire shape across versions, so a daemon of an older
//! build can still be asked about its work and stopped.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use pled_harness_ipc::{self as ipc, Endpoint, ReadHalf, WriteHalf};
use pled_harness_types::ids::ClientId;
use pled_harness_types::{
    ClientHello, Envelope, PROTOCOL_VERSION, Reply, Request, parse_protocol_mismatch,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::{ClientError, ClientOptions};

/// First protocol whose daemon answers `ShutdownIfIdle`.
const SHUTDOWN_IF_IDLE_PROTOCOL: u32 = 14;
/// Budget of one control exchange (connect, `Hello`, one request).
const CONTROL_TIMEOUT: Duration = Duration::from_secs(3);
/// How long a stopped daemon may take to persist and release its socket.
const EXIT_TIMEOUT: Duration = Duration::from_secs(10);
/// Server messages skipped while waiting for one reply (events of a busy daemon).
const MAX_SKIPPED_MESSAGES: usize = 256;

#[derive(Clone, Debug, PartialEq)]
pub struct DaemonStatus {
    pub pid: u32,
    pub version: String,
    pub protocol: u32,
    pub socket: PathBuf,
}

/// Spawn `<exe> serve --socket <path>` fully detached (own process group on Unix, no
/// console and out of the terminal's job on Windows; stdio to `log_file`), return
/// the child pid. Does not wait for the socket.
///
/// `home` is the child's `PLED_HOME`: the daemon lays out its own state from the environment,
/// so a client that works under a home of its own passes it here and the two share one state.
/// `None` leaves the environment alone and the daemon finds the user's.
const DAEMON_BIN_NAME: &str = if cfg!(windows) {
    "pled-daemon.exe"
} else {
    "pled-daemon"
};

/// Prefer a sibling `pled-daemon` binary next to `exe` (or one directory up for
/// `target/*/deps/<test>`) when `exe` is a `pled` or `pled-daemon` executable,
/// leaving custom fake executables passed by tests untouched.
fn resolve_daemon_exe(exe: &Path) -> PathBuf {
    let stem = exe.file_stem().and_then(OsStr::to_str).unwrap_or_default();
    let is_pled_bin = stem == "pled" || stem == "pled-daemon";
    if is_pled_bin && let Some(dir) = exe.parent() {
        for candidate_dir in [
            Some(dir),
            dir.parent(),
            dir.ends_with("out")
                .then(|| dir.ancestors().nth(4))
                .flatten(),
        ]
        .into_iter()
        .flatten()
        {
            let candidate = candidate_dir.join(DAEMON_BIN_NAME);
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    exe.to_path_buf()
}

pub fn spawn_daemon(
    exe: &Path,
    socket: &Path,
    log_file: &Path,
    extra_args: &[String],
    home: Option<&Path>,
) -> Result<u32, ClientError> {
    let daemon_exe = resolve_daemon_exe(exe);
    let exe = daemon_exe.as_path();
    if let Some(parent) = log_file.parent() {
        let p = parent.display();
        std::fs::create_dir_all(parent)
            .map_err(|e| ClientError::Spawn(format!("failed to create log dir {p}: {e}")))?;
    }

    let p = log_file.display();
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_file)
        .map_err(|e| ClientError::Spawn(format!("failed to open log file {p}: {e}")))?;

    let log_err = log
        .try_clone()
        .map_err(|e| ClientError::Spawn(format!("failed to clone log file handle: {e}")))?;

    let mut args: Vec<&OsStr> = vec![
        OsStr::new("serve"),
        OsStr::new("--socket"),
        socket.as_os_str(),
    ];
    args.extend(extra_args.iter().map(OsStr::new));

    #[cfg(unix)]
    let spawned = {
        use std::os::unix::process::CommandExt;
        let mut cmd = std::process::Command::new(exe);
        cmd.args(&args);
        if let Some(home) = home {
            cmd.env("PLED_HOME", home);
        }
        cmd.stdin(std::process::Stdio::null());
        cmd.stdout(log);
        cmd.stderr(log_err);
        cmd.process_group(0);
        cmd.spawn().map(|child| child.id())
    };
    #[cfg(windows)]
    let spawned = crate::daemon_spawn_windows::spawn(
        exe,
        &args,
        home.map(|home| ("PLED_HOME", home.as_os_str())),
        &log,
        &log_err,
    );

    let exe_p = exe.display();
    spawned.map_err(|e| ClientError::Spawn(format!("failed to spawn daemon {exe_p}: {e}")))
}

/// Spawn this build's daemon (`opts.exe`, else the current executable) and wait
/// up to 3 s for its socket.
pub(crate) async fn spawn_and_wait(opts: &ClientOptions, socket: &Path) -> Result<(), ClientError> {
    let exe = match &opts.exe {
        Some(exe) => resolve_daemon_exe(exe),
        None => {
            let current =
                std::env::current_exe().map_err(|error| ClientError::Spawn(error.to_string()))?;
            // Wait: `current_exe()` in an integration test may be a test binary name, so also check sibling `pled-daemon`.
            let sibling = current.parent().and_then(|dir| {
                [
                    Some(dir),
                    dir.parent(),
                    dir.ends_with("out")
                        .then(|| dir.ancestors().nth(4))
                        .flatten(),
                ]
                .into_iter()
                .flatten()
                .map(|d| d.join(DAEMON_BIN_NAME))
                .find(|p| p.is_file())
            });
            sibling.unwrap_or(current)
        }
    };
    spawn_daemon(
        &exe,
        socket,
        &opts.paths.daemon_log(),
        &[],
        opts.daemon_home.as_deref(),
    )?;
    if wait_for_socket(socket, Duration::from_secs(3)).await {
        return Ok(());
    }
    Err(ClientError::Connect {
        path: socket.to_path_buf(),
        source: std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "timed out waiting for daemon socket",
        ),
    })
}

/// Connect, `Hello`, `Ping`, close. `None` when no daemon answers. A daemon of
/// another protocol is reported with its own protocol number.
pub async fn daemon_status(socket: &Path, app_version: &str) -> Option<DaemonStatus> {
    let (mut conn, status) = ControlConn::open(socket, app_version).await.ok()?;
    match conn.request(Request::Ping).await.ok()? {
        Reply::Pong => Some(status),
        _ => None,
    }
}

/// What [`stop_daemon`] achieved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopOutcome {
    /// The daemon exited and released its socket.
    Stopped,
    /// The daemon has running work and exits once it is done; it keeps serving
    /// clients meanwhile and disconnects them when it exits.
    Pending {
        work: pled_harness_types::RunningWork,
    },
}

/// Send `Shutdown{force}` and wait (up to 10 s) for the daemon to exit, unless
/// it answered that it will exit later. Works on a daemon of another protocol;
/// one older than 14 exits at once even without `force`.
pub async fn stop_daemon(
    socket: &Path,
    app_version: &str,
    force: bool,
) -> Result<StopOutcome, ClientError> {
    let (mut conn, status) = ControlConn::open(socket, app_version).await?;
    match conn.request(Request::Shutdown { force }).await? {
        Reply::Ok => {
            drop(conn);
            wait_for_exit(socket, &status).await?;
            Ok(StopOutcome::Stopped)
        }
        Reply::Busy(work) => Ok(StopOutcome::Pending { work }),
        Reply::Error { message } => Err(ClientError::Daemon(message)),
        other => Err(unexpected("shutdown", &other)),
    }
}

/// What [`stop_if_idle`] found.
#[derive(Debug)]
pub(crate) enum IdleStop {
    /// The daemon was idle; it exited and released its socket.
    Stopped(DaemonStatus),
    /// The daemon answered and has running work (or could not say which); it
    /// was left alone.
    Busy(DaemonStatus),
    /// The daemon went away under the probe — another client replaced it, or
    /// it exited on its own. Nothing was decided; connect again.
    Gone,
}

/// Stop the daemon only when it has no running work, and wait for it to exit.
///
/// Protocol 14+ answers `ShutdownIfIdle`: the daemon checks and exits back to
/// back, so only a turn another client starts in that instant can be cut off.
/// An older daemon has no such request, and its `Shutdown{force:false}` exits
/// at once even with running turns. It is asked `RuntimeStats` first and stopped
/// only with no agent running, which leaves a wider window (a turn started
/// between the two requests ends with it) and cannot see background tasks or
/// monitors, which end with it too.
pub(crate) async fn probe_status(
    socket: &Path,
    app_version: &str,
) -> Result<DaemonStatus, ClientError> {
    Ok(ControlConn::open(socket, app_version).await?.1)
}

pub(crate) async fn stop_if_idle(
    socket: &Path,
    app_version: &str,
) -> Result<IdleStop, ClientError> {
    match probe_and_stop(socket, app_version).await {
        Ok(found) => Ok(found),
        Err(error) if is_gone(&error) => {
            log::info!("daemon went away while asked whether it is idle: {error}");
            Ok(IdleStop::Gone)
        }
        Err(error) => Err(error),
    }
}

async fn probe_and_stop(socket: &Path, app_version: &str) -> Result<IdleStop, ClientError> {
    let (mut conn, status) = ControlConn::open(socket, app_version).await?;
    let stopped = if status.protocol >= SHUTDOWN_IF_IDLE_PROTOCOL {
        matches!(conn.request(Request::ShutdownIfIdle).await?, Reply::Ok)
    } else {
        let id = conn.send(Request::RuntimeStats).await?;
        let reply = conn.read_reply_value(id).await?;
        let running = reply
            .pointer("/stats/core/agents_running")
            .and_then(serde_json::Value::as_u64);
        running == Some(0)
            && matches!(
                conn.request(Request::Shutdown { force: false }).await?,
                Reply::Ok
            )
    };
    if !stopped {
        return Ok(IdleStop::Busy(status));
    }
    drop(conn);
    wait_for_exit(socket, &status).await?;
    Ok(IdleStop::Stopped(status))
}

/// The daemon could not be reached or hung up: nobody there to answer.
fn is_gone(error: &ClientError) -> bool {
    matches!(
        error,
        ClientError::Connect { .. } | ClientError::Disconnected | ClientError::Io(_)
    )
}

async fn wait_for_exit(socket: &Path, status: &DaemonStatus) -> Result<(), ClientError> {
    if wait_for_socket_gone(socket, EXIT_TIMEOUT).await {
        return Ok(());
    }
    Err(ClientError::Daemon(format!(
        "daemon pid {} acknowledged the shutdown but kept its socket for {}s",
        status.pid,
        EXIT_TIMEOUT.as_secs()
    )))
}

/// Poll until the socket accepts a connection or `timeout` elapses.
pub async fn wait_for_socket(socket: &Path, timeout: Duration) -> bool {
    poll_socket(socket, timeout, true).await
}

/// Poll until the socket stops accepting connections or `timeout` elapses.
async fn wait_for_socket_gone(socket: &Path, timeout: Duration) -> bool {
    poll_socket(socket, timeout, false).await
}

async fn poll_socket(socket: &Path, timeout: Duration, want_live: bool) -> bool {
    let endpoint = Endpoint::new(socket);
    let start = tokio::time::Instant::now();
    let poll_interval = Duration::from_millis(10);
    loop {
        if ipc::connect(&endpoint).await.is_ok() == want_live {
            return true;
        }
        let elapsed = start.elapsed();
        if elapsed >= timeout {
            return false;
        }
        let remaining = timeout - elapsed;
        tokio::time::sleep(poll_interval.min(remaining)).await;
    }
}

/// One control connection after a successful `Hello`.
struct ControlConn {
    reader: BufReader<ReadHalf>,
    writer: WriteHalf,
    next_id: u64,
}

impl ControlConn {
    /// `Hello` with our protocol; when the daemon names another one (a `Hello`
    /// reply with its number, or the mismatch error of [`parse_protocol_mismatch`])
    /// say `Hello` again in its protocol on a fresh connection.
    async fn open(socket: &Path, app_version: &str) -> Result<(Self, DaemonStatus), ClientError> {
        let mut conn = Self::connect(socket).await?;
        let protocol = match conn.hello(app_version, PROTOCOL_VERSION).await? {
            Reply::Hello {
                daemon_version,
                protocol,
                pid,
                ..
            } if protocol == PROTOCOL_VERSION => {
                let status = DaemonStatus {
                    pid,
                    version: daemon_version,
                    protocol,
                    socket: socket.to_path_buf(),
                };
                return Ok((conn, status));
            }
            Reply::Hello { protocol, .. } => protocol,
            Reply::Error { message } => {
                parse_protocol_mismatch(&message).ok_or(ClientError::Daemon(message))?
            }
            other => return Err(unexpected("hello", &other)),
        };
        let mut conn = Self::connect(socket).await?;
        match conn.hello(app_version, protocol).await? {
            Reply::Hello {
                daemon_version,
                protocol: answered,
                pid,
                ..
            } if answered == protocol => {
                let status = DaemonStatus {
                    pid,
                    version: daemon_version,
                    protocol,
                    socket: socket.to_path_buf(),
                };
                Ok((conn, status))
            }
            Reply::Error { message } => Err(ClientError::Daemon(message)),
            other => Err(unexpected("hello", &other)),
        }
    }

    async fn connect(socket: &Path) -> Result<Self, ClientError> {
        let stream = tokio::time::timeout(CONTROL_TIMEOUT, ipc::connect(&Endpoint::new(socket)))
            .await
            .map_err(|_| ClientError::HandshakeTimeout("connect"))?
            .map_err(|source| ClientError::Connect {
                path: socket.to_path_buf(),
                source,
            })?;
        let (read_half, writer) = stream.into_split();
        Ok(Self {
            reader: BufReader::new(read_half),
            writer,
            next_id: 1,
        })
    }

    async fn hello(&mut self, app_version: &str, protocol: u32) -> Result<Reply, ClientError> {
        self.request(Request::Hello(ClientHello {
            client_id: ClientId::generate(),
            app_version: app_version.to_string(),
            protocol,
            frontend: None,
        }))
        .await
    }

    async fn request(&mut self, req: Request) -> Result<Reply, ClientError> {
        let name = req.name();
        let id = self.send(req).await?;
        let value = self.read_reply_value(id).await?;
        serde_json::from_value(value).map_err(|error| ClientError::UnexpectedReply {
            request: name.into(),
            reply: error.to_string(),
        })
    }

    async fn send(&mut self, req: Request) -> Result<u64, ClientError> {
        let id = self.next_id;
        self.next_id += 1;
        let mut line = serde_json::to_string(&Envelope { id, req })?;
        line.push('\n');
        tokio::time::timeout(CONTROL_TIMEOUT, async {
            self.writer.write_all(line.as_bytes()).await?;
            self.writer.flush().await
        })
        .await
        .map_err(|_| ClientError::HandshakeTimeout("control request"))??;
        Ok(id)
    }

    /// The raw `reply` object answering `id`. Raw, so a reply whose payload
    /// changed shape between builds can still be read field by field.
    async fn read_reply_value(&mut self, id: u64) -> Result<serde_json::Value, ClientError> {
        tokio::time::timeout(CONTROL_TIMEOUT, async {
            let mut line = String::new();
            for _ in 0..MAX_SKIPPED_MESSAGES {
                line.clear();
                if self.reader.read_line(&mut line).await? == 0 {
                    return Err(ClientError::Disconnected);
                }
                let mut message: serde_json::Value = serde_json::from_str(line.trim())?;
                if message.get("channel").and_then(serde_json::Value::as_str) == Some("reply")
                    && message.get("id").and_then(serde_json::Value::as_u64) == Some(id)
                {
                    return Ok(message["reply"].take());
                }
            }
            Err(ClientError::UnexpectedReply {
                request: "control".into(),
                reply: format!("no reply to {id} within {MAX_SKIPPED_MESSAGES} messages"),
            })
        })
        .await
        .map_err(|_| ClientError::HandshakeTimeout("control request"))?
    }
}

fn unexpected(request: &str, reply: &Reply) -> ClientError {
    ClientError::UnexpectedReply {
        request: request.into(),
        reply: format!("{reply:?}"),
    }
}
