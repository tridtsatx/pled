//! One client connection: lifecycle and dispatch of connection-level requests.

mod attach;
mod events;
mod input;
mod remote_policy;
mod requests;
mod wire;

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use pled_harness_core::{Core, path_read::Caller};
use pled_harness_ipc::Stream;
use pled_harness_store::Store;
use pled_harness_types::{Reply, Request, SessionId};
use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::remote::{ConnectionOrigin, RemoteApi, RemoteDevice};
use attach::{AttachRefusal, release_attach_lease};
use events::SessionForwarder;
use input::read_input_line;
use requests::{
    ConnectionRequest, RequestJob, advance_attachment, into_connection_request, is_upload,
    is_voice, send_request_result, spawn_mcp_status_refresh, spawn_request,
};
use wire::stop_wire_writer;

type FileStamp = Option<(Option<std::time::SystemTime>, u64)>;

/// Cached `(mtime, len)` stamps of `config.toml`, `providers.toml`, and
/// `keybindings.toml` so `attach::open` reloads only when any file changed on disk.
#[derive(Clone, Default)]
pub struct ConfigStamp(Arc<std::sync::Mutex<[FileStamp; 3]>>);

impl ConfigStamp {
    pub fn from_paths(paths: &pled_harness_config::Paths) -> Self {
        let stamps = Self::read_all(paths);
        Self(Arc::new(std::sync::Mutex::new(stamps)))
    }

    fn read_meta(path: &std::path::Path) -> FileStamp {
        let meta = std::fs::metadata(path).ok()?;
        Some((meta.modified().ok(), meta.len()))
    }

    fn read_all(paths: &pled_harness_config::Paths) -> [FileStamp; 3] {
        [
            Self::read_meta(&paths.config_file),
            Self::read_meta(&paths.providers_file()),
            Self::read_meta(&paths.keybindings_file()),
        ]
    }

    /// Returns `true` (and updates the stored stamps) if any config file's
    /// `(mtime, len)` differs from the last observed stamp.
    pub(crate) fn check_changed(&self, paths: &pled_harness_config::Paths) -> bool {
        let current = Self::read_all(paths);
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if *guard == current {
            false
        } else {
            *guard = current;
            true
        }
    }

    /// Update the stored stamps after a watcher-triggered reload.
    pub(crate) fn refresh(&self, paths: &pled_harness_config::Paths) {
        let current = Self::read_all(paths);
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = current;
    }
}

/// Shared control handle: shutdown request + connection counter.
#[derive(Clone)]
pub struct ServerControl {
    pub shutdown: tokio_util::sync::CancellationToken,
    /// One-shot "exit when the core goes idle" request; `Shutdown{force:false}`.
    pub graceful_shutdown: tokio_util::sync::CancellationToken,
    pub connections: Arc<std::sync::atomic::AtomicUsize>,
    pub app_version: String,
    pub pid: u32,
    pub host_name: Option<String>,
    pub paths: pled_harness_config::Paths,
    pub disconnected: Arc<tokio::sync::Notify>,
    pub attach_store: Store,
    /// Remote control of this daemon (`remote.enabled`); answers the `Remote*` requests.
    pub remote: RemoteApi,
    /// Cached `config.toml` stamp to avoid reloading unchanged config on every attach.
    pub config_stamp: ConfigStamp,
}

struct ConnectionGuard {
    connections: Arc<std::sync::atomic::AtomicUsize>,
    disconnected: Arc<tokio::sync::Notify>,
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.connections
            .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        self.disconnected.notify_one();
    }
}

const MAX_IN_FLIGHT_REQUESTS: usize = 8;
const MAX_PENDING_REQUESTS: usize = 64;
const MAX_CONTROL_BURST: usize = 8;
const MAX_NDJSON_LINE: usize = 8 * 1024 * 1024;
const SHRINK_LINE_CAPACITY: usize = 64 * 1024;

/// Best-effort local machine hostname for `Reply::Hello.host_name`.
pub(crate) fn system_hostname() -> Option<String> {
    #[cfg(unix)]
    let raw = {
        let mut buf = [0u8; 256];
        let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len() - 1) };
        if rc != 0 {
            return None;
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len() - 1);
        String::from_utf8_lossy(&buf[..end]).into_owned()
    };
    #[cfg(windows)]
    let raw = std::env::var("COMPUTERNAME").ok()?;
    #[cfg(not(any(unix, windows)))]
    let raw = return None;

    sanitize_host_name(&raw)
}

fn sanitize_host_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect();
    let cleaned = cleaned.trim();
    (!cleaned.is_empty()).then(|| cleaned.to_owned())
}

/// Serve one local connection until EOF or shutdown.
pub async fn serve_connection(stream: Stream, core: Arc<Core>, control: ServerControl) {
    let (reader, writer) = stream.into_split();
    serve_connection_inner(reader, writer, core, control, ConnectionOrigin::LocalSocket).await;
}

/// Serve a paired local loopback TCP connection with `LocalTcp` origin policy.
pub async fn serve_local_tcp<S>(
    stream: S,
    core: Arc<Core>,
    control: ServerControl,
    device: RemoteDevice,
) where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (reader, writer) = tokio::io::split(stream);
    serve_connection_inner(
        reader,
        writer,
        core,
        control,
        ConnectionOrigin::LocalTcp(device),
    )
    .await;
}

/// Serve a remote device's session — the plaintext side of its Noise stream — until
/// it ends, exactly like a local connection but with an external remote origin.
pub async fn serve_remote<S>(
    stream: S,
    core: Arc<Core>,
    control: ServerControl,
    device: RemoteDevice,
) where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (reader, writer) = tokio::io::split(stream);
    serve_connection_inner(
        reader,
        writer,
        core,
        control,
        ConnectionOrigin::ExternalRemote(device),
    )
    .await;
}

async fn serve_connection_inner<R, W>(
    reader: R,
    writer: W,
    core: Arc<Core>,
    control: ServerControl,
    origin: ConnectionOrigin,
) where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    control
        .connections
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let _guard = ConnectionGuard {
        connections: Arc::clone(&control.connections),
        disconnected: Arc::clone(&control.disconnected),
    };

    let mut reader = BufReader::new(reader);
    let mut input = Vec::new();
    let writer_finished = CancellationToken::new();

    let (wire, writer_handle) = wire::start_wire_writer(
        writer,
        origin.is_remote(),
        control.shutdown.clone(),
        writer_finished.clone(),
    );
    let dropped_events = Arc::new(AtomicUsize::new(0));
    let Some(hello) = input::handshake(
        &mut reader,
        &mut input,
        &control,
        &writer_finished,
        &wire,
        origin.is_remote(),
    )
    .await
    else {
        stop_wire_writer(wire, writer_handle).await;
        return;
    };

    log::info!(
        "client connected: client_id={} app_version={} origin={origin}",
        hello.client_id,
        hello.app_version
    );

    let frontend = if origin.is_remote() {
        Some(pled_harness_types::ClientFrontend::Remote)
    } else {
        hello.frontend
    };
    let record_frontend = || {
        if let (Some(frontend), Some(telemetry)) = (frontend, pled_harness_telemetry::get()) {
            telemetry.record_frontend(frontend);
        }
    };
    record_frontend();

    // This connection's claim on the upload store: a paired device's uploads count together
    // (a second connection of the same device shares its quota), and what a connection left
    // half-sent goes with it.
    let uploads = core.upload_scope(&match &origin {
        ConnectionOrigin::LocalSocket => format!("local:{}", hello.client_id.as_str()),
        ConnectionOrigin::LocalTcp(device) | ConnectionOrigin::ExternalRemote(device) => {
            format!("remote:{}", device.id)
        }
    });
    let voice = core.voice_scope();
    let (voice_events_tx, mut voice_events_rx) =
        tokio::sync::mpsc::channel::<pled_harness_types::Event>(32);
    let voice_wire = wire.clone();
    let voice_dropped = Arc::clone(&dropped_events);
    let voice_forwarder = tokio::spawn(async move {
        while let Some(event) = voice_events_rx.recv().await {
            if !voice_wire.send_event(0, event, &voice_dropped).await {
                break;
            }
        }
    });

    let mut attached_session: Option<SessionId> = None;
    // Which agents' high-volume events this connection wants; everything until `Subscribe`.
    let interest = crate::interest::new_shared();
    let mut attach_lease = None;
    let mut forwarder_handle: Option<SessionForwarder> = None;

    let global_handle = events::spawn_global_forwarder(&core, &wire, &dropped_events);

    let attachment_generation = Arc::new(AtomicU64::new(0));
    let mut attachment_cancel = CancellationToken::new();
    let mut background_tasks = JoinSet::new();
    let mut request_tasks = JoinSet::new();
    let mut pending_requests: VecDeque<RequestJob> = VecDeque::with_capacity(MAX_PENDING_REQUESTS);
    let mut control_streak = 0;

    'serve: loop {
        while let Some(result) = background_tasks.try_join_next() {
            if let Err(error) = result {
                log::warn!("background task failed: {error}");
            }
        }
        let current_generation = attachment_generation.load(Ordering::Acquire);
        while control_streak < MAX_CONTROL_BURST {
            let Some(result) = request_tasks.try_join_next() else {
                break;
            };
            control_streak += 1;
            if !send_request_result(&wire, Some(result), current_generation).await {
                break 'serve;
            }
        }
        while request_tasks.len() < MAX_IN_FLIGHT_REQUESTS {
            let Some(job) = pending_requests.pop_front() else {
                break;
            };
            if job.session.is_some() && job.generation != current_generation {
                if !wire
                    .send_reply(
                        job.id,
                        Reply::Error {
                            message: "request cancelled by connection lifecycle transition".into(),
                        },
                    )
                    .await
                {
                    break 'serve;
                }
                continue;
            }
            spawn_request(
                &core,
                job,
                &mut request_tasks,
                &attachment_generation,
                &attachment_cancel,
                &control.shutdown,
            );
        }
        tokio::select! {
            biased;
            _ = control.shutdown.cancelled() => break,
            _ = writer_finished.cancelled() => {
                log::warn!("client {} disconnected: wire writer stopped", hello.client_id);
                break;
            }
            read = read_input_line(&mut reader, &mut input) => {
                control_streak = 0;
                let decoded = input::decode_request(read, &input, &wire).await;
                if input.capacity() > SHRINK_LINE_CAPACITY {
                    input = Vec::new();
                }
                let envelope = match decoded {
                    Ok(Some(envelope)) => envelope,
                    Ok(None) => continue,
                    Err(_) => break,
                };
                // A connection can span a period boundary or an opt-in.
                record_frontend();
                let caller = if origin.is_remote() {
                    Caller::Remote
                } else {
                    Caller::Local
                };
                if origin.is_remote()
                    && let Err(message) =
                        remote_policy::check_request(&envelope.envelope.req, &origin)
                {
                    if !wire
                        .send_reply(envelope.envelope.id, Reply::Error { message })
                        .await
                    {
                        break;
                    }
                    continue;
                }
                let idempotency_key = envelope.idempotency_key;
                let history_limit = envelope.history_limit;
                let after_item_seq = envelope.after_item_seq;
                let id = envelope.envelope.id;
                let request = match into_connection_request(envelope.envelope.req) {
                    Ok(request) => request,
                    Err(request) => {
                        // Uploads, voice streams, and usage overview need no session, so a re-attach never cancels them.
                        let session = if is_upload(&request)
                            || is_voice(&request)
                            || matches!(*request, Request::GetUsageOverview { .. })
                        {
                            None
                        } else {
                            attached_session.clone()
                        };
                        let job = RequestJob {
                            id,
                            request: *request,
                            session,
                            generation: attachment_generation.load(Ordering::Acquire),
                            caller,
                            origin: origin.clone(),
                            uploads: uploads.clone(),
                            voice: voice.clone(),
                            voice_events: voice_events_tx.clone(),
                        };
                        if request_tasks.len() < MAX_IN_FLIGHT_REQUESTS {
                            spawn_request(
                                &core,
                                job,
                                &mut request_tasks,
                                &attachment_generation,
                                &attachment_cancel,
                                &control.shutdown,
                            );
                        } else if pending_requests.len() < MAX_PENDING_REQUESTS {
                            pending_requests.push_back(job);
                        } else if !wire.send_reply(
                            id,
                            Reply::Error {
                                message: "request queue full".into(),
                            },
                        ).await {
                            break;
                        }
                        continue;
                    }
                };

                let mut attach_barrier = None;
                let mut cancel_shutdown_after_reply = false;
                let mut graceful_after_reply = false;
                let mut final_reply = false;
                let reply = match request {
                    ConnectionRequest::Hello => Reply::Error {
                        message: "already initialized".to_string(),
                    },
                    ConnectionRequest::Attach(attach) => {
                        advance_attachment(&attachment_generation, &mut attachment_cancel);
                        release_attach_lease(&core, &mut attach_lease);
                        log::info!("client {} attaching: attach={attach:?}", hello.client_id);
                        pled_harness_telemetry::heartbeat();
                        spawn_mcp_status_refresh(&core, &mut background_tasks);
                        if let Some(forwarder) = forwarder_handle.take() {
                            forwarder.stop().await;
                        }
                        attached_session = None;

                        let Some(session) = attach::open(
                            &core,
                            &control,
                            &hello.client_id,
                            idempotency_key.as_deref(),
                            attach,
                            &origin,
                        ).await else {
                            break;
                        };
                        match session {
                            Err(error) => {
                                log::warn!("client {} attach failed: {error}", hello.client_id);
                                match error {
                                    AttachRefusal::NoModel => Reply::NoModel,
                                    AttachRefusal::Other(message) => Reply::Error { message },
                                }
                            }
                            Ok((session_id, lease)) => {
                                let headless = if frontend == Some(pled_harness_types::ClientFrontend::Run) {
                                    core.session(&session_id).map(|s| s.attach_headless())
                                } else {
                                    None
                                };
                                attach_lease = Some((lease, headless));
                                log::info!(
                                    "client {} attached to session {session_id}",
                                    hello.client_id
                                );

                                match events::subscribe_session(
                                    &core,
                                    &session_id,
                                    &wire,
                                    &dropped_events,
                                    &interest,
                                    history_limit,
                                    after_item_seq,
                                ).await {
                                    Err(message) => {
                                        release_attach_lease(&core, &mut attach_lease);
                                        Reply::Error { message: message.to_string() }
                                    }
                                    Ok((forwarder, barrier, snapshot)) => {
                                        forwarder_handle = Some(forwarder);
                                        attached_session = Some(session_id);
                                        attach_barrier = Some(barrier);
                                        Reply::Attached(snapshot)
                                    }
                                }
                            }
                        }
                    }
                    ConnectionRequest::Detach => {
                        advance_attachment(&attachment_generation, &mut attachment_cancel);
                        release_attach_lease(&core, &mut attach_lease);
                        log::info!(
                            "client {} detaching from session {attached_session:?}",
                            hello.client_id
                        );
                        spawn_mcp_status_refresh(&core, &mut background_tasks);
                        if let Some(forwarder) = forwarder_handle.take() {
                            forwarder.stop().await;
                        }
                        attached_session = None;
                        Reply::Ok
                    }
                    ConnectionRequest::CloseSession => {
                        advance_attachment(&attachment_generation, &mut attachment_cancel);
                        release_attach_lease(&core, &mut attach_lease);
                        if let Some(session_id) = attached_session.clone() {
                            log::info!("client {} closing session {session_id}", hello.client_id);
                            tokio::select! {
                                biased;
                                _ = control.shutdown.cancelled() => break,
                                _ = core.close_session(&session_id) => {}
                            }
                        }
                        if let Some(forwarder) = forwarder_handle.take() {
                            forwarder.stop().await;
                        }
                        attached_session = None;
                        Reply::Ok
                    }
                    ConnectionRequest::Ping => {
                        spawn_mcp_status_refresh(&core, &mut background_tasks);
                        Reply::Pong
                    }
                    ConnectionRequest::Subscribe { agents, all } => {
                        crate::interest::apply(&interest, agents, all);
                        Reply::Ok
                    }
                    ConnectionRequest::DebugStats => Reply::DebugStats(core.debug_stats()),
                    ConnectionRequest::Remote(request) => control.remote.handle(request, &origin),
                    ConnectionRequest::UpdateInstall if origin.is_remote() => Reply::Error {
                        message: "a remote device cannot update the daemon".to_string(),
                    },
                    ConnectionRequest::UpdateInstall => core
                        .handle_global(&Request::UpdateInstall)
                        .await
                        .unwrap_or_else(|| Reply::Error {
                            message: "update is not available".to_string(),
                        }),
                    ConnectionRequest::TelemetryChange(_) if origin.is_remote() => Reply::Error {
                        message: "a remote device cannot change telemetry".to_string(),
                    },
                    ConnectionRequest::DiskChange(_) if origin.is_remote() => Reply::Error {
                        message: "a remote device cannot delete files on this machine".to_string(),
                    },
                    ConnectionRequest::DiskChange(request) => core
                        .handle_global(&request)
                        .await
                        .unwrap_or_else(|| Reply::Error {
                            message: "disk clean-up is not available".to_string(),
                        }),
                    ConnectionRequest::TelemetryChange(request) => core
                        .handle_global(&request)
                        .await
                        .unwrap_or_else(|| Reply::Error {
                            message: "telemetry is not available".to_string(),
                        }),
                    // A paired phone drives agents; it does not get to stop the daemon
                    // it could then never reach again.
                    ConnectionRequest::Shutdown { .. } | ConnectionRequest::ShutdownIfIdle
                        if origin.is_remote() =>
                    {
                        Reply::Error {
                            message: "a remote device cannot stop the daemon".to_string(),
                        }
                    }
                    ConnectionRequest::Shutdown { force: true } => {
                        advance_attachment(&attachment_generation, &mut attachment_cancel);
                        cancel_shutdown_after_reply = true;
                        final_reply = true;
                        Reply::Ok
                    }
                    // No running work: exit now, as with `force`. Otherwise
                    // the server loop exits once the work is done; cancelling
                    // `control.shutdown` here would kill it. The request is armed
                    // after the reply is flushed, so the exit it triggers cannot
                    // swallow the reply.
                    ConnectionRequest::Shutdown { force: false } => {
                        final_reply = true;
                        let work = core.running_work();
                        if work.is_none() {
                            advance_attachment(&attachment_generation, &mut attachment_cancel);
                            cancel_shutdown_after_reply = true;
                            Reply::Ok
                        } else {
                            graceful_after_reply = true;
                            Reply::Busy(work)
                        }
                    }
                    ConnectionRequest::ShutdownIfIdle => {
                        let work = core.running_work();
                        if work.is_none() {
                            advance_attachment(&attachment_generation, &mut attachment_cancel);
                            cancel_shutdown_after_reply = true;
                            final_reply = true;
                            Reply::Ok
                        } else {
                            Reply::Busy(work)
                        }
                    }
                };

                if matches!(&reply, Reply::TelemetryStatus(status) if status.enabled) {
                    record_frontend();
                }
                let reply_sent = if final_reply {
                    wire.send_reply_final(id, reply).await
                } else {
                    wire.send_reply(id, reply).await
                };
                if let Some(barrier) = attach_barrier
                    && barrier.send(true).is_err()
                {
                    log::warn!("session event forwarder stopped before attach barrier release");
                }
                if graceful_after_reply {
                    control.graceful_shutdown.cancel();
                }
                if cancel_shutdown_after_reply {
                    control.shutdown.cancel();
                    break;
                }
                if !reply_sent {
                    break;
                }
            }
            result = request_tasks.join_next(), if !request_tasks.is_empty() => {
                if !send_request_result(
                    &wire,
                    result,
                    attachment_generation.load(Ordering::Acquire),
                ).await {
                    break;
                }
            }
        }
    }

    attachment_cancel.cancel();
    release_attach_lease(&core, &mut attach_lease);
    background_tasks.abort_all();
    while background_tasks.join_next().await.is_some() {}
    request_tasks.abort_all();
    while request_tasks.join_next().await.is_some() {}

    if let Some(forwarder) = forwarder_handle.take() {
        forwarder.stop().await;
    }
    voice_forwarder.abort();
    let _ = voice_forwarder.await;
    global_handle.abort();
    let _ = global_handle.await;
    log::info!("client {} disconnected", hello.client_id);
    stop_wire_writer(wire, writer_handle).await;
}

#[cfg(test)]
#[path = "connection_tests.rs"]
mod connection_tests;
