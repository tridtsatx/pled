//! `Client`: one connection with reconnect.

mod commands;
mod commands_v38;
mod hello;
mod reconnect;
mod requests;
mod transport;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use pled_harness_types::ids::ClientId;
use pled_harness_types::{AgentId, PROTOCOL_VERSION, Reply, SessionId};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{RwLock, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

pub use commands_v38::{GenerateMediaParams, SaveMemoryParams};
pub use transport::Connector;
use transport::Dial;

use crate::daemon_version::{DaemonVersionChange, Reconciled, Seen, VersionCheck, reconcile};
use crate::{
    AttachAttempt, ClientError, ClientEvent, ClientEventContext, ClientExt, ClientOptions,
    EventReceiver, EventSink, LifecycleState, lock,
};

/// The last `Subscribe` sent on this client (`agents`, `all`), or `None` when it never
/// narrowed its stream. Shared with the supervisor, which replays it on reconnect.
pub(crate) type DesiredInterest = Arc<Mutex<Option<(Vec<AgentId>, bool)>>>;

pub struct Client {
    opts: ClientOptions,
    local_socket: Option<PathBuf>,
    client_id: ClientId,
    next_id: Arc<AtomicU64>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Reply>>>>,
    pending_attaches: Arc<Mutex<HashMap<u64, AttachAttempt>>>,
    session_gate: Arc<RwLock<()>>,
    writer_tx: Arc<Mutex<Option<mpsc::Sender<String>>>>,
    connected: Arc<AtomicBool>,
    host_name: Arc<std::sync::RwLock<Option<String>>>,
    lifecycle: Arc<LifecycleState>,
    cancel_token: CancellationToken,
    interest: DesiredInterest,
    supervisor_handle: Option<tokio::task::JoinHandle<()>>,
}

impl Client {
    /// Connect (spawning the daemon when allowed), send `Hello`, start the reader.
    /// The returned receiver yields `ClientEvent`s (the first is `Connected`).
    /// A daemon of an older build is replaced first when idle (see
    /// [`crate::daemon_version`]); at most once per call.
    pub async fn connect(opts: ClientOptions) -> Result<(Client, EventReceiver), ClientError> {
        let socket_path = opts.socket_path();
        let mut version = VersionCheck::default();
        let (handshake, hello) = loop {
            let settled = version.settled();
            let (handshake, hello) = match hello::handshake(&opts, &socket_path).await {
                Ok(pair) => pair,
                // Cut mid-`Hello`: most likely another client is replacing an
                // older daemon right now; the next try finds (or spawns) the
                // new one. Only for a client that may spawn, as only such
                // clients replace daemons.
                Err(ClientError::Disconnected) if !settled && opts.spawn_daemon => {
                    version.reconnect(None);
                    continue;
                }
                Err(error) => return Err(error),
            };
            let hello = match hello {
                Ok(hello) => hello,
                Err(protocol) => {
                    let protocol_error = ClientError::Protocol {
                        daemon: protocol,
                        client: PROTOCOL_VERSION,
                    };
                    if settled {
                        return Err(protocol_error);
                    }
                    match reconcile(&opts, &socket_path, Seen::OtherProtocol(protocol)).await? {
                        Reconciled::Reconnect(change) => {
                            version.reconnect(change);
                            continue;
                        }
                        Reconciled::Keep(_) => return Err(protocol_error),
                    }
                }
            };
            if settled || hello.daemon_version == opts.app_version {
                break (handshake, hello);
            }
            let seen = Seen::SameProtocol(hello.daemon_version.clone());
            match reconcile(&opts, &socket_path, seen).await? {
                Reconciled::Keep(change) => {
                    version.keep(change);
                    break (handshake, hello);
                }
                // The old daemon is gone, and this connection with it.
                Reconciled::Reconnect(change) => version.reconnect(change),
            }
        };
        Self::start(
            opts,
            Dial::Socket(socket_path),
            handshake,
            hello,
            version.change,
        )
        .await
    }

    /// Connect over a stream that is not the local daemon's socket (a remote link): say
    /// `Hello` on `stream`, and on a lost connection open the next one with `connector`.
    /// Nothing local happens: the daemon is never spawned, replaced or version-checked,
    /// and a protocol the client does not speak is an error.
    pub async fn connect_stream<S>(
        stream: S,
        connector: Connector,
        opts: ClientOptions,
    ) -> Result<(Client, EventReceiver), ClientError>
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (handshake, hello) = hello::say_hello(&opts, transport::split_stream(stream)).await?;
        let hello = hello.map_err(|daemon| ClientError::Protocol {
            daemon,
            client: PROTOCOL_VERSION,
        })?;
        Self::start(opts, Dial::Remote(connector), handshake, hello, None).await
    }

    /// The connection after `Hello`: first events, the writer and the supervisor.
    async fn start(
        opts: ClientOptions,
        dial: Dial,
        handshake: hello::Handshake,
        hello: hello::DaemonHello,
        version_change: Option<DaemonVersionChange>,
    ) -> Result<(Client, EventReceiver), ClientError> {
        let hello::Handshake {
            reader,
            write_half,
            client_id,
            cancel_token,
            buffered_events,
        } = handshake;
        let hello::DaemonHello {
            daemon_version,
            pid,
            host_name,
        } = hello;
        log::info!(
            "connected to daemon: pid={pid}, daemon_version={daemon_version}, client_id={client_id}"
        );
        let host_name_slot = Arc::new(std::sync::RwLock::new(host_name));

        let (events_tx, events_rx) = EventSink::channel(cancel_token.clone());
        let dropped_events = Arc::new(AtomicUsize::new(0));
        let lifecycle = Arc::new(LifecycleState::new(1));
        if buffered_events.overflowed() {
            return Err(ClientError::UnexpectedReply {
                request: "hello".into(),
                reply: "event buffer overflow".into(),
            });
        }
        let buffered_events = buffered_events.into_events();
        reconnect::emit_event(
            &events_tx,
            &dropped_events,
            ClientEvent::Connected {
                context: lifecycle.context(),
                daemon_version,
                pid,
                version_change,
            },
        )
        .await;
        for event in buffered_events {
            match event {
                reconnect::BufferedServerEvent::Event { seq, event } => {
                    if !event.is_global() {
                        continue;
                    }
                    if let Some(context) = lifecycle.accepted_event_context(seq, event.as_ref()) {
                        reconnect::emit_event(
                            &events_tx,
                            &dropped_events,
                            ClientEvent::Event {
                                context,
                                seq,
                                event: *event,
                            },
                        )
                        .await;
                    }
                }
                reconnect::BufferedServerEvent::Resync { current_seq } => {
                    if let Some(context) = lifecycle.accepted_resync_context(current_seq) {
                        events_tx.emit_resync(context, current_seq);
                    }
                }
            }
        }

        let writer =
            reconnect::spawn_writer(write_half, cancel_token.clone(), opts.request_timeout);
        let writer_tx_holder = Arc::new(Mutex::new(Some(writer.sender())));
        let next_id = Arc::new(AtomicU64::new(2));
        let pending = Arc::new(Mutex::new(HashMap::new()));
        let pending_attaches = Arc::new(Mutex::new(HashMap::new()));
        let session_gate = Arc::new(RwLock::new(()));
        let connected = Arc::new(AtomicBool::new(true));
        let interest: DesiredInterest = Arc::new(Mutex::new(None));
        let local_socket = dial.socket().map(Path::to_path_buf);
        let supervisor_handle = tokio::spawn(reconnect::run_supervisor(reconnect::SupervisorCtx {
            reader,
            dial,
            client_id: client_id.clone(),
            opts: opts.clone(),
            next_id: next_id.clone(),
            pending: pending.clone(),
            pending_attaches: pending_attaches.clone(),
            events_tx,
            dropped_events,
            writer_tx_holder: writer_tx_holder.clone(),
            writer: Some(writer),
            connected: connected.clone(),
            host_name: host_name_slot.clone(),
            lifecycle: lifecycle.clone(),
            cancel_token: cancel_token.clone(),
            interest: interest.clone(),
        }));

        Ok((
            Client {
                opts,
                local_socket,
                client_id,
                next_id,
                pending,
                pending_attaches,
                session_gate,
                writer_tx: writer_tx_holder,
                connected,
                host_name: host_name_slot,
                lifecycle,
                cancel_token,
                interest,
                supervisor_handle: Some(supervisor_handle),
            },
            events_rx,
        ))
    }

    pub fn client_id(&self) -> &ClientId {
        &self.client_id
    }

    pub fn event_context(&self) -> ClientEventContext {
        self.lifecycle.context()
    }

    pub fn session_event_floor(&self) -> u64 {
        self.lifecycle.session_event_floor()
    }

    fn current_session(&self) -> Option<SessionId> {
        self.lifecycle.session()
    }

    pub fn session(&self) -> Option<SessionId> {
        self.current_session()
    }

    /// The local daemon socket path, or `None` for remote connections.
    pub fn socket_path(&self) -> Option<&Path> {
        self.local_socket.as_deref()
    }

    /// The configured executable path, falling back to `std::env::current_exe()`.
    pub fn exe_path(&self) -> Option<PathBuf> {
        self.opts
            .exe
            .clone()
            .or_else(|| std::env::current_exe().ok())
    }

    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }

    pub fn host_name(&self) -> Option<String> {
        self.host_name
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn host_name_handle(&self) -> Arc<std::sync::RwLock<Option<String>>> {
        Arc::clone(&self.host_name)
    }

    /// Stop the reader/reconnect loop and close the socket.
    pub async fn close(mut self) {
        log::info!("closing client connection (client_id={})", self.client_id);
        self.cancel_token.cancel();
        self.connected.store(false, Ordering::Relaxed);
        *lock(&self.writer_tx) = None;
        reconnect::fail_pending(&self.pending, &self.pending_attaches);
        if let Some(handle) = self.supervisor_handle.take() {
            let _ = handle.await;
        }
    }
}

impl ClientExt for Client {
    fn attached_session(&self) -> Option<SessionId> {
        self.session()
    }
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("client_id", &self.client_id)
            .field("connected", &self.is_connected())
            .field("session", &self.session())
            .finish()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.cancel_token.cancel();
    }
}
