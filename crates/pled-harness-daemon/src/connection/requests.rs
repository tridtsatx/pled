//! Request routing, asynchronous execution and attachment generation fences.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use pled_harness_core::uploads::UploadScope;
use pled_harness_core::voice::{VoiceEventSink, VoiceScope};
use pled_harness_core::{Core, path_read::Caller};
use pled_harness_types::{AgentId, Attach, Event, Reply, Request, SessionId};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use super::remote_policy;
use super::wire::WireSender;
use crate::remote::{ConnectionOrigin, RemoteRequest};

/// Fire-and-forget MCP status refresh. `ListMcpServers` walks the pool —
/// listing prompts of a ready server can start a lazy one — so it always
/// runs detached; a client reply must never wait on it.
pub(super) fn spawn_mcp_status_refresh(core: &Arc<Core>, tasks: &mut JoinSet<()>) {
    let core = Arc::clone(core);
    tasks.spawn(async move {
        let _ = core.handle_global(&Request::ListMcpServers).await;
    });
}

pub(super) struct RequestJob {
    pub(super) id: u64,
    pub(super) request: Request,
    pub(super) session: Option<SessionId>,
    pub(super) generation: u64,
    /// Who sent it: decides which files `StatPaths` / `ReadPath` serve.
    pub(super) caller: Caller,
    /// Full connection origin (`LocalSocket`, `LocalTcp`, `ExternalRemote`) for policy checks.
    pub(super) origin: ConnectionOrigin,
    /// The connection's claim on the upload store: the pieces of an upload go through it.
    pub(super) uploads: Arc<UploadScope>,
    /// Connection-scoped voice transcription stream (dropped on disconnect).
    pub(super) voice: Arc<VoiceScope>,
    /// Bounded channel into the single per-connection voice event forwarder task.
    pub(super) voice_events: mpsc::Sender<Event>,
}

/// Whether `request` is a piece of an upload: no session needed (so a re-attach cannot
/// cancel it) and answered through the connection's upload scope.
pub(super) fn is_upload(request: &Request) -> bool {
    matches!(request, Request::UploadChunk { .. })
}

/// Whether `request` belongs to the connection's voice transcription stream.
pub(super) fn is_voice(request: &Request) -> bool {
    matches!(
        request,
        Request::VoiceStart { .. }
            | Request::VoiceChunk { .. }
            | Request::VoiceFinish { .. }
            | Request::VoiceCancel { .. }
    )
}

pub(super) struct RequestResult {
    id: u64,
    generation: u64,
    session_bound: bool,
    reply: Option<Reply>,
}

pub(super) enum ConnectionRequest {
    Hello,
    Attach(Attach),
    Detach,
    CloseSession,
    Shutdown {
        force: bool,
    },
    ShutdownIfIdle,
    Ping,
    /// Narrow the high-volume session events this connection receives.
    Subscribe {
        agents: Vec<AgentId>,
        all: bool,
    },
    /// Daemon counters for benchmarks and diagnostics.
    DebugStats,
    /// Remote control: link status, pairing, the device list.
    Remote(RemoteRequest),
    /// Replace the daemon's own binary with the newest release: the machine's user only.
    UpdateInstall,
    /// Switch telemetry, replace its id or delete its data: the machine's user only (a
    /// paired device must not opt this machine in).
    TelemetryChange(Request),
    /// Clear the cache or delete old logs: the machine's user only.
    DiskChange(Request),
}

/// `Err` hands back the request for core, boxed: `Request` is large and travels on.
pub(super) fn into_connection_request(request: Request) -> Result<ConnectionRequest, Box<Request>> {
    match request {
        Request::Hello(_) => Ok(ConnectionRequest::Hello),
        Request::Attach(attach) => Ok(ConnectionRequest::Attach(attach)),
        Request::Detach => Ok(ConnectionRequest::Detach),
        Request::CloseSession => Ok(ConnectionRequest::CloseSession),
        Request::Shutdown { force } => Ok(ConnectionRequest::Shutdown { force }),
        Request::ShutdownIfIdle => Ok(ConnectionRequest::ShutdownIfIdle),
        Request::Ping => Ok(ConnectionRequest::Ping),
        Request::Subscribe { agents, all } => Ok(ConnectionRequest::Subscribe { agents, all }),
        Request::DebugStats => Ok(ConnectionRequest::DebugStats),
        Request::UpdateInstall => Ok(ConnectionRequest::UpdateInstall),
        request @ (Request::TelemetrySetEnabled { .. }
        | Request::TelemetryNewId
        | Request::TelemetryDeleteData) => Ok(ConnectionRequest::TelemetryChange(request)),
        request @ (Request::DiskClearCache | Request::DiskDeleteOldLogs) => {
            Ok(ConnectionRequest::DiskChange(request))
        }
        Request::RemoteStatus => Ok(ConnectionRequest::Remote(RemoteRequest::Status)),
        Request::RemoteStartPairing => Ok(ConnectionRequest::Remote(RemoteRequest::StartPairing)),
        Request::RemoteStartLocalPairing => {
            Ok(ConnectionRequest::Remote(RemoteRequest::StartLocalPairing))
        }
        Request::RemoteCancelPairing => Ok(ConnectionRequest::Remote(RemoteRequest::CancelPairing)),
        Request::RemoteRenameDevice { device, name } => {
            Ok(ConnectionRequest::Remote(RemoteRequest::Rename {
                device,
                name,
            }))
        }
        Request::RemoteRevokeDevice { device } => {
            Ok(ConnectionRequest::Remote(RemoteRequest::Revoke { device }))
        }
        request => Err(Box::new(request)),
    }
}

fn cancelled_result(id: u64, generation: u64, session_bound: bool) -> RequestResult {
    RequestResult {
        id,
        generation,
        session_bound,
        reply: None,
    }
}

fn attachment_lease_held(
    generation: &AtomicU64,
    lease: &CancellationToken,
    shutdown: &CancellationToken,
    session_bound: bool,
    job_generation: u64,
) -> bool {
    !session_bound
        || (!lease.is_cancelled()
            && generation.load(Ordering::Acquire) == job_generation
            && !shutdown.is_cancelled())
}

async fn execute_request(
    core: Arc<Core>,
    job: RequestJob,
    attachment_generation: Arc<AtomicU64>,
    attachment_cancel: CancellationToken,
    shutdown: CancellationToken,
) -> RequestResult {
    let session_bound = job.session.is_some();
    if !attachment_lease_held(
        &attachment_generation,
        &attachment_cancel,
        &shutdown,
        session_bound,
        job.generation,
    ) {
        return cancelled_result(job.id, job.generation, session_bound);
    }

    let RequestJob {
        id,
        request,
        session,
        generation,
        caller,
        origin,
        uploads,
        voice,
        voice_events,
    } = job;
    if origin.is_remote()
        && let Err(message) = remote_policy::check_request(&request, &origin)
    {
        return RequestResult {
            id,
            generation,
            session_bound,
            reply: Some(Reply::Error { message }),
        };
    }
    let reply = match session {
        // An upload piece needs no session; it is answered from the connection's scope.
        None if is_upload(&request) => {
            tokio::select! {
                biased;
                _ = shutdown.cancelled() => {
                    return cancelled_result(id, generation, false);
                }
                reply = core.handle_upload(&uploads, request) => reply,
            }
        }
        None if is_voice(&request) => {
            let emit: VoiceEventSink = Arc::new(move |event| {
                if voice_events.try_send(event).is_err() {
                    log::debug!("voice event dropped: per-connection queue full or closed");
                }
            });
            tokio::select! {
                biased;
                _ = shutdown.cancelled() => {
                    return cancelled_result(id, generation, false);
                }
                reply = core.handle_voice(&voice, request, emit) => reply,
            }
        }
        Some(session) => {
            tokio::select! {
                biased;
                _ = attachment_cancel.cancelled() => {
                    return cancelled_result(id, generation, true);
                }
                _ = shutdown.cancelled() => {
                    return cancelled_result(id, generation, true);
                }
                reply = core.handle_from(&session, request, caller) => reply,
            }
        }
        None => {
            tokio::select! {
                biased;
                _ = shutdown.cancelled() => {
                    return cancelled_result(id, generation, false);
                }
                reply = core.handle_global(&request) => reply.unwrap_or(Reply::Error {
                    message: "not attached to a session".to_string(),
                }),
            }
        }
    };
    let stale = session_bound
        && (attachment_cancel.is_cancelled()
            || attachment_generation.load(Ordering::Acquire) != generation);
    RequestResult {
        id,
        generation,
        session_bound,
        reply: (!stale).then_some(reply),
    }
}

pub(super) fn spawn_request(
    core: &Arc<Core>,
    job: RequestJob,
    tasks: &mut JoinSet<RequestResult>,
    attachment_generation: &Arc<AtomicU64>,
    attachment_cancel: &CancellationToken,
    shutdown: &CancellationToken,
) {
    let core = Arc::clone(core);
    let attachment_generation = Arc::clone(attachment_generation);
    let attachment_cancel = attachment_cancel.clone();
    let shutdown = shutdown.clone();
    tasks.spawn(execute_request(
        core,
        job,
        attachment_generation,
        attachment_cancel,
        shutdown,
    ));
}

pub(super) fn advance_attachment(
    generation: &Arc<AtomicU64>,
    cancellation: &mut CancellationToken,
) {
    cancellation.cancel();
    generation.fetch_add(1, Ordering::SeqCst);
    *cancellation = CancellationToken::new();
}

pub(super) async fn send_request_result(
    wire: &WireSender,
    result: Option<Result<RequestResult, tokio::task::JoinError>>,
    current_generation: u64,
) -> bool {
    match result {
        Some(Ok(result)) => {
            let reply = match result.reply {
                Some(reply) if !result.session_bound || result.generation == current_generation => {
                    reply
                }
                _ => Reply::Error {
                    message: "request cancelled by connection lifecycle transition".into(),
                },
            };
            wire.send_reply(result.id, reply).await
        }
        Some(Err(error)) => {
            log::warn!("request task failed: {error}");
            true
        }
        None => true,
    }
}

#[cfg(test)]
#[path = "requests_tests.rs"]
mod requests_tests;
