//! Per-agent local-socket MCP server and stream↔MCP bridge for loop transports.
//!
//! Each agent backed by an external CLI transport (Claude Code, Antigravity)
//! exposes its Pled Harness toolset on a private local socket (Unix: a `0600`
//! socket in a `0700` dir; Windows: an owner-only named pipe, `pled-harness-ipc`).
//! The CLI launches `pled mcp-bridge --socket <path>`, which
//! relays stdio JSON-RPC to this endpoint. Incoming `tools/call` requests run
//! through Pled Harness's own `execute_one` path (precheck, hooks, permissions,
//! transcript, history commit) and pair with streamed `ToolCallStart` events
//! so every call gets one transcript cell and well-formed `ToolUse`/`ToolResult`
//! history.

mod bridge;
mod pairing;
mod server;
mod step;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use pled_harness_ipc::{self as ipc, Endpoint};
use pled_harness_mcp::server::{ServerInfo, ToolServer};
use rand::RngCore as _;
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

pub(crate) use bridge::{ActiveTurn, TurnBridge};
pub(crate) use server::load_image_b64;

use server::TransportToolServer;

use crate::CoreError;
use pled_harness_types::ToolDefinition;

/// Maximum concurrent bridge connections accepted on one agent's MCP socket.
/// Owner: [`TransportMcpEndpoint`]'s accept task; released when connections close.
const MAX_MCP_CONNECTIONS: usize = 16;

/// Per-agent local socket serving `pled_harness_mcp::server::serve`.
///
/// Removing the socket file and cancelling the accept loop happen both on
/// [`Self::shutdown`] and synchronously on [`Drop`].
pub(crate) struct TransportMcpEndpoint {
    socket_path: PathBuf,
    bridge: Arc<TurnBridge>,
    shutdown: CancellationToken,
    accept_task: Mutex<Option<JoinHandle<()>>>,
}

impl TransportMcpEndpoint {
    pub(crate) fn start(
        transport_id: &str,
        tools: Vec<ToolDefinition>,
    ) -> Result<Arc<Self>, CoreError> {
        let socket_path = create_mcp_socket_path()?;
        let listener = ipc::bind(&Endpoint::new(&socket_path)).map_err(CoreError::Io)?;

        let bridge = TurnBridge::new();
        let server: Arc<dyn ToolServer> = Arc::new(TransportToolServer {
            transport_id: transport_id.to_string(),
            tools,
            bridge: Arc::clone(&bridge),
        });
        let shutdown = CancellationToken::new();
        let accept_shutdown = shutdown.clone();
        let conn_sem = Arc::new(Semaphore::new(MAX_MCP_CONNECTIONS));

        let handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    _ = accept_shutdown.cancelled() => break,
                    accepted = listener.accept() => {
                        let stream = match accepted {
                            Ok(stream) => stream,
                            Err(err) => {
                                log::warn!("transport MCP socket accept error: {err}");
                                break;
                            }
                        };
                        let Ok(permit) = Arc::clone(&conn_sem).try_acquire_owned() else {
                            log::warn!("transport MCP socket connection limit ({MAX_MCP_CONNECTIONS}) reached");
                            drop(stream);
                            continue;
                        };
                        let conn_server = Arc::clone(&server);
                        let conn_cancel = accept_shutdown.child_token();
                        tokio::spawn(async move {
                            let _permit = permit;
                            let (read_half, write_half) = stream.into_split();
                            let serve_fut = pled_harness_mcp::server::serve(
                                read_half,
                                write_half,
                                conn_server,
                                ServerInfo::default(),
                            );
                            tokio::select! {
                                biased;
                                _ = conn_cancel.cancelled() => {}
                                res = serve_fut => {
                                    if let Err(err) = res {
                                        log::debug!("transport MCP connection ended: {err}");
                                    }
                                }
                            }
                        });
                    }
                }
            }
        });

        Ok(Arc::new(Self {
            socket_path,
            bridge,
            shutdown,
            accept_task: Mutex::new(Some(handle)),
        }))
    }

    pub(crate) fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    pub(crate) fn bridge(&self) -> &Arc<TurnBridge> {
        &self.bridge
    }

    pub(crate) async fn shutdown(&self) {
        self.bridge.clear_active();
        self.shutdown.cancel();
        let handle = self
            .accept_task
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(handle) = handle {
            handle.abort();
            let _ = handle.await;
        }
        let _ = std::fs::remove_file(&self.socket_path);
    }
}

impl Drop for TransportMcpEndpoint {
    fn drop(&mut self) {
        self.bridge.clear_active();
        self.shutdown.cancel();
        if let Some(handle) = self
            .accept_task
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
        {
            handle.abort();
        }
        let _ = std::fs::remove_file(&self.socket_path);
    }
}

fn create_mcp_socket_path() -> Result<PathBuf, CoreError> {
    let mut bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    let mut hex = String::with_capacity(32);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    let filename = format!("{hex}.sock");

    let preferred_dir = match std::env::var_os("XDG_RUNTIME_DIR").filter(|s| !s.is_empty()) {
        Some(xdg) => PathBuf::from(xdg).join("pled").join("mcp"),
        None => pled_harness_config::Paths::discover()
            .runtime_dir
            .join("mcp"),
    };
    let candidate = preferred_dir.join(&filename);
    // A named pipe: the path only names it, so there is no file or directory to make.
    #[cfg(not(unix))]
    {
        Ok(candidate)
    }
    #[cfg(unix)]
    {
        let (dir, socket_path) =
            if pled_harness_config::socket::check_socket_path(&candidate).is_ok() {
                (preferred_dir, candidate)
            } else {
                // Not `temp_dir()`: macOS `$TMPDIR` is long enough to overflow `sun_path` again.
                let short_dir = pled_harness_config::socket::short_private_dir().join("mcp");
                let short_path = short_dir.join(&filename);
                (short_dir, short_path)
            };
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::create_dir_all(&dir).map_err(CoreError::Io)?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
            .map_err(CoreError::Io)?;
        Ok(socket_path)
    }
}
