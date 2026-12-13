//! Accept loop, per-connection handling, connect policy and the denial log.

use std::io;
use std::net::{IpAddr, SocketAddr};
#[cfg(unix)]
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
#[cfg(windows)]
use tokio::net::{TcpListener as ProxyListener, TcpStream as ProxyStream};
#[cfg(unix)]
use tokio::net::{UnixListener as ProxyListener, UnixStream as ProxyStream};
use tokio::sync::Semaphore;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::timeout;

use super::allow::{Allowlist, normalize};
use super::head::{Head, MAX_HEAD_BYTES, Target, forward_bytes, head_end, parse_head};
use super::relay::relay;

/// Distinct `host:port` refusals remembered; further ones are only counted.
pub const MAX_DENIALS: usize = 64;

#[derive(Clone, Debug)]
pub struct ProxyConfig {
    /// `example.com` / `*.example.com`, see [`Allowlist`].
    pub hosts: Vec<String>,
    pub ports: Vec<u16>,
    pub max_connections: usize,
    pub idle_timeout: Duration,
    pub connect_timeout: Duration,
    pub header_timeout: Duration,
    /// Also reach loopback, link-local and unspecified addresses. Off in
    /// production (an allowed name must not lead back to this machine); tests
    /// need it to talk to a local server.
    pub allow_local_addresses: bool,
}

impl ProxyConfig {
    pub fn new(hosts: Vec<String>) -> Self {
        Self {
            hosts,
            ports: vec![80, 443],
            max_connections: 64,
            idle_timeout: super::DEFAULT_IDLE_TIMEOUT,
            connect_timeout: super::DEFAULT_CONNECT_TIMEOUT,
            header_timeout: Duration::from_secs(10),
            allow_local_addresses: false,
        }
    }
}

/// One refused destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Denial {
    pub host: String,
    pub port: u16,
    pub count: u64,
}

/// Bounded record of what the proxy refused, for the UI and the log.
#[derive(Debug, Default)]
pub struct DenialLog {
    inner: Mutex<LogInner>,
}

#[derive(Debug, Default)]
struct LogInner {
    entries: Vec<Denial>,
    /// Refusals for destinations that did not fit.
    dropped: u64,
}

impl DenialLog {
    fn record(&self, host: &str, port: u16) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = inner
            .entries
            .iter_mut()
            .find(|e| e.host == host && e.port == port)
        {
            entry.count += 1;
        } else if inner.entries.len() < MAX_DENIALS {
            log::warn!("sandbox proxy: refused {host}:{port} (not in the network allowlist)");
            inner.entries.push(Denial {
                host: host.to_owned(),
                port,
                count: 1,
            });
        } else {
            inner.dropped += 1;
        }
    }

    pub fn snapshot(&self) -> Vec<Denial> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .clone()
    }

    /// Refusals whose destination did not fit into [`MAX_DENIALS`].
    pub fn dropped(&self) -> u64 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).dropped
    }
}

/// A running proxy. Dropping it stops accepting, closes open connections
/// and removes the Unix socket file, when present.
#[derive(Debug)]
pub struct SandboxProxy {
    #[cfg(unix)]
    socket: PathBuf,
    #[cfg(windows)]
    port: u16,
    denials: Arc<DenialLog>,
    task: JoinHandle<()>,
}

struct Shared {
    allow: Allowlist,
    config: ProxyConfig,
    denials: Arc<DenialLog>,
}

impl SandboxProxy {
    /// Listen on `socket` (a stale socket is replaced; mode 0600). Must be
    /// called inside a tokio runtime.
    #[cfg(unix)]
    pub fn start(socket: &Path, config: ProxyConfig) -> io::Result<Self> {
        use std::os::unix::fs::{FileTypeExt, PermissionsExt};

        let allow = Allowlist::new(&config.hosts, &config.ports)?;
        if socket
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_socket())
        {
            std::fs::remove_file(socket)?;
        }
        if let Some(parent) = socket.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let listener = ProxyListener::bind(socket)?;
        if let Err(err) = std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600)) {
            let _ = std::fs::remove_file(socket);
            return Err(err);
        }
        let (denials, task) = Self::serve(listener, allow, config);
        Ok(Self {
            socket: socket.to_owned(),
            denials,
            task,
        })
    }

    /// Listen directly on an ephemeral IPv4 loopback port, without a relay.
    /// Must be called inside a tokio runtime.
    #[cfg(windows)]
    pub fn start(config: ProxyConfig) -> io::Result<Self> {
        let allow = Allowlist::new(&config.hosts, &config.ports)?;
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let listener = ProxyListener::from_std(listener)?;
        let (denials, task) = Self::serve(listener, allow, config);
        Ok(Self {
            port,
            denials,
            task,
        })
    }

    fn serve(
        listener: ProxyListener,
        allow: Allowlist,
        config: ProxyConfig,
    ) -> (Arc<DenialLog>, JoinHandle<()>) {
        let denials = Arc::new(DenialLog::default());
        let shared = Arc::new(Shared {
            allow,
            config,
            denials: Arc::clone(&denials),
        });
        (denials, tokio::spawn(accept_loop(listener, shared)))
    }

    #[cfg(windows)]
    pub fn port(&self) -> u16 {
        self.port
    }

    #[cfg(unix)]
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    pub fn denials(&self) -> &DenialLog {
        &self.denials
    }
}

impl Drop for SandboxProxy {
    fn drop(&mut self) {
        self.task.abort();
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.socket);
    }
}

async fn accept_loop(listener: ProxyListener, shared: Arc<Shared>) {
    let slots = Arc::new(Semaphore::new(shared.config.max_connections.max(1)));
    // Dropped with this task: aborts every open connection.
    let mut conns = JoinSet::new();
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            // Out of descriptors or similar: back off instead of spinning.
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        };
        while conns.try_join_next().is_some() {}
        let Ok(permit) = Arc::clone(&slots).try_acquire_owned() else {
            conns.spawn(reply(
                stream,
                "503 Service Unavailable",
                "too many connections",
                shared.config.idle_timeout,
            ));
            continue;
        };
        let shared = Arc::clone(&shared);
        conns.spawn(async move {
            handle(stream, &shared).await;
            drop(permit);
        });
    }
}

async fn reply(mut stream: ProxyStream, status: &str, why: &str, idle: Duration) {
    let body = format!("pled sandbox proxy: {why}\n");
    let text = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = timeout(idle, stream.write_all(text.as_bytes())).await;
}

async fn handle(mut client: ProxyStream, shared: &Shared) {
    let cfg = &shared.config;
    let Ok(Ok(Some((buf, end)))) = timeout(cfg.header_timeout, read_head(&mut client)).await else {
        return reply(
            client,
            "400 Bad Request",
            "no valid request head",
            cfg.idle_timeout,
        )
        .await;
    };
    let (head_bytes, rest) = buf.split_at(end);
    let head = match parse_head(head_bytes) {
        Ok(head) => head,
        Err(why) => return reply(client, "400 Bad Request", why, cfg.idle_timeout).await,
    };
    let (host, port) = match &head.target {
        Target::Tunnel { host, port } | Target::Forward { host, port, .. } => (host, *port),
    };
    if !shared.allow.allows(host, port) {
        shared.denials.record(&normalize(host), port);
        return reply(
            client,
            "403 Forbidden",
            "destination not in the network allowlist",
            cfg.idle_timeout,
        )
        .await;
    }
    let mut upstream = match connect(host, port, cfg).await {
        Ok(stream) => stream,
        Err(why) => return reply(client, "502 Bad Gateway", &why, cfg.idle_timeout).await,
    };
    let handshake = finish_handshake(&mut client, &head, rest, &mut upstream);
    if !matches!(timeout(cfg.idle_timeout, handshake).await, Ok(Some(()))) {
        log::debug!("sandbox proxy: connection to {host}:{port} ended early");
        return;
    }
    drop(buf);
    drop(head);
    relay(client, upstream, cfg.idle_timeout).await;
}

/// Answer the client and send any buffered bytes before starting the relay.
async fn finish_handshake(
    client: &mut ProxyStream,
    head: &Head,
    rest: &[u8],
    upstream: &mut TcpStream,
) -> Option<()> {
    match &head.target {
        Target::Tunnel { .. } => {
            client
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .await
                .ok()?;
        }
        Target::Forward { .. } => upstream.write_all(&forward_bytes(head)?).await.ok()?,
    }
    upstream.write_all(rest).await.ok()
}

/// The buffer may contain body bytes after the returned end of the head.
pub(super) async fn read_head(
    client: &mut (impl AsyncRead + Unpin),
) -> io::Result<Option<(Vec<u8>, usize)>> {
    let mut input = client.take(MAX_HEAD_BYTES as u64);
    let mut buf = Vec::with_capacity(1024);
    while input.limit() > 0 {
        // Only a terminator straddling this read can start in the previous bytes.
        let start = buf.len().saturating_sub(3);
        if input.read_buf(&mut buf).await? == 0 {
            return Ok(None);
        }
        if let Some(end) = head_end(&buf[start..]) {
            return Ok(Some((buf, start + end)));
        }
    }
    Ok(None)
}

/// Resolve and connect, refusing addresses that lead back to this machine.
async fn connect(host: &str, port: u16, cfg: &ProxyConfig) -> Result<TcpStream, String> {
    let limit = cfg.connect_timeout;
    let addrs: Vec<SocketAddr> = match normalize(host).parse::<IpAddr>() {
        Ok(ip) => vec![SocketAddr::new(ip, port)],
        Err(_) => timeout(limit, tokio::net::lookup_host((host, port)))
            .await
            .map_err(|_| "name resolution timed out".to_owned())?
            .map_err(|err| format!("cannot resolve {host}: {err}"))?
            .collect(),
    };
    let allowed: Vec<_> = addrs
        .into_iter()
        .filter(|a| cfg.allow_local_addresses || !is_local(a.ip()))
        .collect();
    if allowed.is_empty() {
        return Err(format!("{host} resolves to a local address"));
    }
    let mut last = String::from("no address");
    for addr in allowed {
        match timeout(limit, TcpStream::connect(addr)).await {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(err)) => last = err.to_string(),
            Err(_) => last = "connect timed out".to_owned(),
        }
    }
    Err(format!("cannot connect to {host}:{port}: {last}"))
}

/// Loopback, unspecified, link-local (cloud metadata), multicast, broadcast.
/// Private ranges stay reachable: the user allowed that name explicitly.
fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_unspecified()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_broadcast()
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_local(IpAddr::V4(v4));
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}
