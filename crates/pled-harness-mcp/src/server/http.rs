//! In-process loopback Streamable HTTP/1.1 MCP hub (MCP spec 2025-03-26 / 2025-06-18).
//!
//! Binds lazily on `127.0.0.1:0`, serves per-agent routes authenticated by random
//! 256-bit bearer tokens, returns `401` without `WWW-Authenticate` on auth failure
//! (preventing OAuth discovery), returns `405` on `GET`, and runs zero timers while idle.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex as StdMutex, RwLock as StdRwLock};
use std::time::Duration;

use rand::RngCore;
use tokio::net::TcpListener;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::dispatch::RequestKey;
use super::http_handler::handle_connection;
use super::types::{MAX_INFLIGHT_CALLS, McpServerError, ServerInfo, ToolServer};

/// Maximum concurrent TCP connections accepted by [`HttpMcpHub`].
pub const MAX_HTTP_CONNS: usize = 64;
/// Maximum simultaneously registered routes on one [`HttpMcpHub`].
pub const MAX_ROUTES: usize = 128;
/// Maximum active `Mcp-Session-Id` entries tracked per route (FIFO eviction).
pub const MAX_SESSIONS_PER_ROUTE: usize = 16;
/// Active-only keepalive interval emitted during an in-flight SSE `tools/call`.
pub const SSE_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(25);
pub(super) const IDLE_KEEPALIVE_TIMEOUT: Duration = Duration::from_secs(60);
pub(super) const ROUTE_PREFIX: &str = "/mcp/";

pub(super) type InflightKey = (Option<String>, RequestKey);

pub(super) struct SessionState {
    order: VecDeque<String>,
    tokens: HashMap<String, CancellationToken>,
}

impl SessionState {
    fn new() -> Self {
        Self {
            order: VecDeque::new(),
            tokens: HashMap::new(),
        }
    }

    pub(super) fn insert(
        &mut self,
        sid: String,
        parent_cancel: &CancellationToken,
    ) -> CancellationToken {
        while self.order.len() >= MAX_SESSIONS_PER_ROUTE {
            if let Some(evicted) = self.order.pop_front()
                && let Some(tok) = self.tokens.remove(&evicted)
            {
                tok.cancel();
            }
        }
        let tok = parent_cancel.child_token();
        self.order.push_back(sid.clone());
        self.tokens.insert(sid, tok.clone());
        tok
    }

    pub(super) fn get_token(&self, sid: &str) -> Option<CancellationToken> {
        self.tokens.get(sid).cloned()
    }

    pub(super) fn remove(&mut self, sid: &str) -> bool {
        let Some(tok) = self.tokens.remove(sid) else {
            return false;
        };
        tok.cancel();
        self.order.retain(|item| item != sid);
        true
    }
}

pub(super) struct RouteEntry {
    pub(super) bearer_token: String,
    pub(super) server: Arc<dyn ToolServer>,
    pub(super) info: ServerInfo,
    pub(super) cancel: CancellationToken,
    pub(super) sessions: StdMutex<SessionState>,
    pub(super) inflight_sem: Arc<Semaphore>,
    pub(super) inflight: StdMutex<HashMap<InflightKey, CancellationToken>>,
}

impl RouteEntry {
    pub(super) fn cancel_inflight(&self, session_id: Option<&str>, key: &RequestKey) {
        let lookup = (session_id.map(ToString::to_string), key.clone());
        if let Some(tok) = lock_std(&self.inflight).get(&lookup) {
            tok.cancel();
        }
    }

    fn remove_inflight(&self, key: &InflightKey) {
        lock_std(&self.inflight).remove(key);
    }

    fn cancel_all(&self) {
        self.cancel.cancel();
        for tok in lock_std(&self.inflight).values() {
            tok.cancel();
        }
    }
}

pub(super) struct InflightGuard {
    pub(super) route: Arc<RouteEntry>,
    pub(super) key: InflightKey,
    pub(super) _permit: OwnedSemaphorePermit,
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        self.route.remove_inflight(&self.key);
    }
}

/// Loopback Streamable HTTP/1.1 MCP hub serving multiple isolated per-agent routes.
pub struct HttpMcpHub {
    port: u16,
    routes: Arc<StdRwLock<HashMap<String, Arc<RouteEntry>>>>,
    shutdown: CancellationToken,
    accept_task: StdMutex<Option<JoinHandle<()>>>,
}

impl std::fmt::Debug for HttpMcpHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpMcpHub")
            .field("port", &self.port)
            .field("routes", &read_std(&self.routes).len())
            .finish()
    }
}

impl HttpMcpHub {
    /// Binds a new hub on `127.0.0.1:0` and starts accepting connections until [`Self::shutdown`].
    pub async fn bind() -> Result<Arc<Self>, McpServerError> {
        Self::bind_with_keepalive(SSE_KEEPALIVE_INTERVAL).await
    }

    pub(crate) async fn bind_with_keepalive(
        keepalive_interval: Duration,
    ) -> Result<Arc<Self>, McpServerError> {
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await?;
        let port = listener.local_addr()?.port();
        let routes = Arc::new(StdRwLock::new(HashMap::new()));
        let shutdown = CancellationToken::new();
        let conn_sem = Arc::new(Semaphore::new(MAX_HTTP_CONNS));

        let loop_routes = Arc::clone(&routes);
        let loop_shutdown = shutdown.clone();
        let accept_task = tokio::spawn(accept_loop(
            listener,
            port,
            loop_routes,
            loop_shutdown,
            conn_sem,
            keepalive_interval,
        ));

        Ok(Arc::new(Self {
            port,
            routes,
            shutdown,
            accept_task: StdMutex::new(Some(accept_task)),
        }))
    }

    /// Bound IPv4 loopback TCP port.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Registers a new bearer-authenticated route backed by `server`.
    ///
    /// Dropping the returned [`HttpMcpRouteGuard`] removes the route immediately and
    /// cancels all in-flight tool calls on it.
    pub fn register_route(
        self: &Arc<Self>,
        server: Arc<dyn ToolServer>,
        info: ServerInfo,
    ) -> Result<HttpMcpRouteGuard, McpServerError> {
        if self.shutdown.is_cancelled() {
            return Err(McpServerError::Shutdown);
        }
        let route_id = random_hex::<16>();
        let bearer_token = random_hex::<32>();
        let entry = Arc::new(RouteEntry {
            bearer_token: bearer_token.clone(),
            server,
            info,
            cancel: self.shutdown.child_token(),
            sessions: StdMutex::new(SessionState::new()),
            inflight_sem: Arc::new(Semaphore::new(MAX_INFLIGHT_CALLS)),
            inflight: StdMutex::new(HashMap::new()),
        });
        {
            let mut map = write_std(&self.routes);
            if map.len() >= MAX_ROUTES {
                return Err(McpServerError::TooManyRoutes {
                    max_routes: MAX_ROUTES,
                });
            }
            map.insert(route_id.clone(), entry);
        }
        let url = format!("http://127.0.0.1:{}{ROUTE_PREFIX}{route_id}", self.port);
        Ok(HttpMcpRouteGuard {
            hub: Arc::clone(self),
            route_id,
            url,
            bearer_token,
            active: true,
        })
    }

    /// Removes a route immediately and cancels all in-flight calls belonging to it.
    pub fn unregister_route(&self, route_id: &str) {
        let removed = write_std(&self.routes).remove(route_id);
        if let Some(entry) = removed {
            entry.cancel_all();
        }
    }

    /// Stops accepting new connections, unregisters all routes, and cancels in-flight calls.
    pub fn shutdown(&self) {
        self.shutdown.cancel();
        let drained: Vec<Arc<RouteEntry>> = write_std(&self.routes)
            .drain()
            .map(|(_, entry)| entry)
            .collect();
        for entry in drained {
            entry.cancel_all();
        }
        if let Some(handle) = lock_std(&self.accept_task).take() {
            handle.abort();
        }
    }
}

impl Drop for HttpMcpHub {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// RAII registration guard returned by [`HttpMcpHub::register_route`].
pub struct HttpMcpRouteGuard {
    hub: Arc<HttpMcpHub>,
    route_id: String,
    url: String,
    bearer_token: String,
    active: bool,
}

impl std::fmt::Debug for HttpMcpRouteGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpMcpRouteGuard")
            .field("route_id", &self.route_id)
            .field("url", &self.url)
            .field("active", &self.active)
            .finish()
    }
}

impl HttpMcpRouteGuard {
    /// Random route identifier appended under `/mcp/`.
    pub fn route_id(&self) -> &str {
        &self.route_id
    }

    /// Full loopback URL (`http://127.0.0.1:<port>/mcp/<route_id>`).
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Secret 256-bit bearer token required in `Authorization: Bearer <token>`.
    pub fn bearer_token(&self) -> &str {
        &self.bearer_token
    }

    /// Unregisters the route immediately (equivalent to dropping the guard).
    pub fn unregister(mut self) {
        if self.active {
            self.active = false;
            self.hub.unregister_route(&self.route_id);
        }
    }
}

impl Drop for HttpMcpRouteGuard {
    fn drop(&mut self) {
        if self.active {
            self.active = false;
            self.hub.unregister_route(&self.route_id);
        }
    }
}

async fn accept_loop(
    listener: TcpListener,
    port: u16,
    routes: Arc<StdRwLock<HashMap<String, Arc<RouteEntry>>>>,
    shutdown: CancellationToken,
    conn_sem: Arc<Semaphore>,
    keepalive_interval: Duration,
) {
    loop {
        let accepted = tokio::select! {
            _ = shutdown.cancelled() => break,
            res = listener.accept() => res,
        };
        let Ok((stream, _peer)) = accepted else {
            continue;
        };
        let Ok(permit) = Arc::clone(&conn_sem).try_acquire_owned() else {
            drop(stream);
            continue;
        };
        let conn_routes = Arc::clone(&routes);
        let conn_shutdown = shutdown.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let _ = stream.set_nodelay(true);
            let _ = handle_connection(stream, port, conn_routes, conn_shutdown, keepalive_interval)
                .await;
        });
    }
}

pub(super) fn random_hex<const N: usize>() -> String {
    let mut bytes = [0u8; N];
    rand::rng().fill_bytes(&mut bytes);
    let mut out = String::with_capacity(N * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub(super) fn lock_std<T>(mutex: &StdMutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(super) fn read_std<T>(lock: &StdRwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    lock.read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn write_std<T>(lock: &StdRwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
