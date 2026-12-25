//! The first connection of `Client::connect`: socket (spawning the daemon when
//! allowed) and `Hello`.

use std::path::Path;

use pled_harness_ipc::{self as ipc, Endpoint};
use pled_harness_types::ids::ClientId;
use pled_harness_types::{
    ClientHello, Envelope, PROTOCOL_VERSION, Reply, Request, parse_protocol_mismatch,
};
use tokio_util::sync::CancellationToken;

use super::reconnect::{self, BufferedEvents};
use super::transport::{self, Reader, Writer};
use crate::{ClientError, ClientOptions};

pub(super) struct Handshake {
    pub(super) reader: Reader,
    pub(super) write_half: Writer,
    pub(super) client_id: ClientId,
    pub(super) cancel_token: CancellationToken,
    pub(super) buffered_events: BufferedEvents,
}

/// A daemon that accepted our `Hello`.
pub(super) struct DaemonHello {
    pub(super) daemon_version: String,
    pub(super) pid: u32,
    pub(super) host_name: Option<String>,
}

/// Connect and say `Hello`. `Err(protocol)` in the pair: the daemon speaks that
/// other protocol and refused us (the connection is then useless).
pub(super) async fn handshake(
    opts: &ClientOptions,
    socket_path: &Path,
) -> Result<(Handshake, Result<DaemonHello, u32>), ClientError> {
    log::info!("connecting to daemon at {}", socket_path.display());
    let endpoint = Endpoint::new(socket_path);
    let stream = match ipc::connect(&endpoint).await {
        Ok(stream) => stream,
        Err(connect_err) if opts.spawn_daemon => {
            log::info!("no daemon answered ({connect_err}); spawning one");
            crate::daemon_ctl::spawn_and_wait(opts, socket_path).await?;
            ipc::connect(&endpoint)
                .await
                .map_err(|source| ClientError::Connect {
                    path: socket_path.to_path_buf(),
                    source,
                })?
        }
        Err(connect_err) => {
            return Err(ClientError::Connect {
                path: socket_path.to_path_buf(),
                source: connect_err,
            });
        }
    };

    let (read_half, write_half) = stream.into_split();
    say_hello(opts, transport::halves(read_half, write_half)).await
}

pub(super) fn envelope(opts: &ClientOptions, client_id: &ClientId) -> Envelope {
    Envelope {
        id: 1,
        req: Request::Hello(ClientHello {
            client_id: client_id.clone(),
            app_version: opts.app_version.clone(),
            protocol: PROTOCOL_VERSION,
            frontend: opts.frontend,
        }),
    }
}

/// `Hello` over an already open connection (a remote link, or the socket above).
pub(super) async fn say_hello(
    opts: &ClientOptions,
    (mut reader, mut write_half): (Reader, Writer),
) -> Result<(Handshake, Result<DaemonHello, u32>), ClientError> {
    let client_id = ClientId::generate();
    let cancel_token = CancellationToken::new();
    let hello = envelope(opts, &client_id);
    reconnect::write_handshake(&mut write_half, &hello, opts.request_timeout, &cancel_token)
        .await
        .map_err(reconnect::client_error)?;
    let (reply, buffered_events) =
        reconnect::read_reply_handshake(&mut reader, 1, opts.request_timeout, &cancel_token)
            .await
            .map_err(|failure| reconnect::client_error(failure.kind))?;
    let hello = match reply {
        Reply::Hello {
            daemon_version,
            protocol,
            pid,
            host_name,
        } if protocol == PROTOCOL_VERSION => Ok(DaemonHello {
            daemon_version,
            pid,
            host_name,
        }),
        Reply::Hello { protocol, .. } => Err(protocol),
        Reply::Error { message } => match parse_protocol_mismatch(&message) {
            Some(protocol) => Err(protocol),
            None => {
                log::warn!("daemon rejected hello: {message}");
                return Err(ClientError::Daemon(message));
            }
        },
        other => {
            return Err(ClientError::UnexpectedReply {
                request: "hello".into(),
                reply: format!("{other:?}"),
            });
        }
    };
    if let Err(protocol) = &hello {
        log::warn!("protocol version mismatch: daemon={protocol}, client={PROTOCOL_VERSION}");
    }
    let handshake = Handshake {
        reader,
        write_half,
        client_id,
        cancel_token,
        buffered_events,
    };
    Ok((handshake, hello))
}
