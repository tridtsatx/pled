//! Relay configuration: limits plus the bind address and proxy trust. `Cli` is the env/flag
//! surface of the binary; `Config` is what the server runs on (tests build it directly).

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

use clap::Parser;

use crate::proxy::TrustedProxies;

/// Largest relay payload accepted (matches `pled_harness_remote::relay_wire::MAX_PAYLOAD`).
pub const MAX_PAYLOAD: usize = 65535 + 1;

#[derive(Clone)]
pub struct Config {
    pub bind: SocketAddr,
    /// Largest payload of one frame in bytes (a host frame adds its 2-byte header on top).
    pub max_frame: usize,
    pub max_devices: u8,
    pub max_rooms: usize,
    pub max_conns_per_ip: usize,
    pub rate_frames_per_sec: u64,
    pub burst_frames: u64,
    pub rate_bytes_per_sec: u64,
    pub burst_bytes: u64,
    /// A connection that sent nothing (not even a pong) for this long is closed.
    pub idle_timeout: Duration,
    /// How often the relay pings every connection; keep it well below `idle_timeout`.
    pub ping_interval: Duration,
    /// How long a sender waits for room in a full peer queue before that peer is dropped.
    pub stall_timeout: Duration,
    /// Peers whose `X-Forwarded-For` is believed.
    pub trusted_proxies: TrustedProxies,
    /// Directory whose files `/download/*` serves; `None` turns downloads (and the landing's
    /// Download section) off.
    pub downloads_dir: Option<PathBuf>,
    /// Directory the opt-in telemetry reports are stored in (one JSONL file per id); `None`
    /// turns every telemetry route off (404).
    pub telemetry_dir: Option<PathBuf>,
    /// GitHub repository (`owner/name`) for server-side star count caching (`GET /v1/github`).
    /// Empty disables the route.
    pub github_repo: String,
    /// Optional GitHub API bearer token to raise rate limits.
    pub github_token: Option<String>,
    /// Test observation point: sees every binary frame and the room count.
    #[cfg(feature = "testing")]
    pub probe: Option<std::sync::Arc<crate::testing::Probe>>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind: SocketAddr::from(([0, 0, 0, 0], 8080)),
            max_frame: MAX_PAYLOAD,
            max_devices: 8,
            max_rooms: 1024,
            max_conns_per_ip: 16,
            rate_frames_per_sec: 200,
            burst_frames: 400,
            rate_bytes_per_sec: 8 << 20,
            burst_bytes: 16 << 20,
            idle_timeout: Duration::from_secs(70),
            ping_interval: Duration::from_secs(25),
            stall_timeout: Duration::from_secs(10),
            trusted_proxies: TrustedProxies::none(),
            downloads_dir: None,
            telemetry_dir: None,
            github_repo: "tridtsatx/pled".to_string(),
            github_token: None,
            #[cfg(feature = "testing")]
            probe: None,
        }
    }
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("bind", &self.bind)
            .field("max_frame", &self.max_frame)
            .field("max_devices", &self.max_devices)
            .field("max_rooms", &self.max_rooms)
            .field("max_conns_per_ip", &self.max_conns_per_ip)
            .field("downloads_dir", &self.downloads_dir)
            .field("telemetry_dir", &self.telemetry_dir)
            .field("github_repo", &self.github_repo)
            .field(
                "github_token",
                &self.github_token.as_ref().map(|_| "<redacted>"),
            )
            .finish_non_exhaustive()
    }
}

#[derive(Parser)]
#[command(
    name = "pled-relay",
    version,
    about = "End-to-end encrypted relay for pled remote control"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
    /// Address to listen on.
    #[arg(long, env = "PLED_RELAY_BIND", default_value = "0.0.0.0:8080")]
    pub bind: SocketAddr,
    /// Largest frame payload in bytes (clamped to `MAX_PAYLOAD`).
    #[arg(long, env = "PLED_RELAY_MAX_FRAME", default_value_t = MAX_PAYLOAD)]
    pub max_frame: usize,
    /// Devices per room (1..=255).
    #[arg(long, env = "PLED_RELAY_MAX_DEVICES", default_value_t = 8)]
    pub max_devices: u8,
    #[arg(long, env = "PLED_RELAY_MAX_ROOMS", default_value_t = 1024)]
    pub max_rooms: usize,
    #[arg(long, env = "PLED_RELAY_MAX_CONNS_PER_IP", default_value_t = 16)]
    pub max_conns_per_ip: usize,
    /// Sustained frames per second per connection.
    #[arg(long, env = "PLED_RELAY_RATE_FRAMES", default_value_t = 200)]
    pub rate_frames_per_sec: u64,
    #[arg(long, env = "PLED_RELAY_BURST_FRAMES", default_value_t = 400)]
    pub burst_frames: u64,
    /// Sustained bytes per second per connection.
    #[arg(long, env = "PLED_RELAY_RATE_BYTES", default_value_t = 8 << 20)]
    pub rate_bytes_per_sec: u64,
    #[arg(long, env = "PLED_RELAY_BURST_BYTES", default_value_t = 16 << 20)]
    pub burst_bytes: u64,
    /// Seconds of silence before a connection is closed.
    #[arg(long, env = "PLED_RELAY_IDLE_SECS", default_value_t = 70)]
    pub idle_secs: u64,
    /// Seconds between the relay's pings.
    #[arg(long, env = "PLED_RELAY_PING_SECS", default_value_t = 25)]
    pub ping_secs: u64,
    #[arg(long, env = "PLED_RELAY_STALL_SECS", default_value_t = 10)]
    pub stall_secs: u64,
    /// Comma-separated IPs/CIDRs of reverse proxies whose X-Forwarded-For is trusted. Empty: the
    /// header is ignored and the socket peer is the client.
    #[arg(long, env = "PLED_RELAY_TRUSTED_PROXY", value_delimiter = ',')]
    pub trusted_proxy: Vec<String>,
    /// Directory of pled binaries to serve under /download/ (unset: downloads are off).
    #[arg(long, env = "PLED_RELAY_DOWNLOADS_DIR")]
    pub downloads_dir: Option<PathBuf>,
    /// Directory to store opt-in anonymous telemetry reports in (unset: the telemetry routes are
    /// off). Created if missing.
    #[arg(long, env = "PLED_RELAY_TELEMETRY_DIR")]
    pub telemetry_dir: Option<PathBuf>,
    /// GitHub repo (`owner/name`) polled server-side for `GET /v1/github` (empty disables).
    #[arg(long, env = "PLED_RELAY_GITHUB_REPO", default_value = "tridtsatx/pled")]
    pub github_repo: String,
    /// Optional GitHub API token for `GET /v1/github`.
    #[arg(long, env = "PLED_RELAY_GITHUB_TOKEN")]
    pub github_token: Option<String>,
}

impl std::fmt::Debug for Cli {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cli")
            .field("bind", &self.bind)
            .field("downloads_dir", &self.downloads_dir)
            .field("telemetry_dir", &self.telemetry_dir)
            .field("github_repo", &self.github_repo)
            .field(
                "github_token",
                &self.github_token.as_ref().map(|_| "<redacted>"),
            )
            .finish_non_exhaustive()
    }
}

#[derive(clap::Subcommand, Debug)]
pub enum Command {
    /// Probe GET /healthz on the bind port of this process's configuration (for the container
    /// HEALTHCHECK, since the image has no shell or curl). Exits 0 when healthy.
    Healthcheck,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("bad trusted proxy {0:?}: expected an IP or an IP/prefix")]
    Proxy(String),
    #[error("max_devices must be 1..=255")]
    Devices,
    #[error("ping interval must be positive and shorter than the idle timeout")]
    Timers,
}

impl TryFrom<&Cli> for Config {
    type Error = ConfigError;

    fn try_from(cli: &Cli) -> Result<Self, ConfigError> {
        if cli.max_devices == 0 {
            return Err(ConfigError::Devices);
        }
        if cli.ping_secs == 0 || cli.ping_secs >= cli.idle_secs {
            return Err(ConfigError::Timers);
        }
        let trusted: Vec<&str> = cli
            .trusted_proxy
            .iter()
            .map(String::as_str)
            .filter(|s| !s.is_empty())
            .collect();
        Ok(Self {
            bind: cli.bind,
            max_frame: cli.max_frame.min(MAX_PAYLOAD),
            max_devices: cli.max_devices,
            max_rooms: cli.max_rooms,
            max_conns_per_ip: cli.max_conns_per_ip,
            rate_frames_per_sec: cli.rate_frames_per_sec,
            burst_frames: cli.burst_frames,
            rate_bytes_per_sec: cli.rate_bytes_per_sec,
            burst_bytes: cli.burst_bytes,
            idle_timeout: Duration::from_secs(cli.idle_secs),
            ping_interval: Duration::from_secs(cli.ping_secs),
            stall_timeout: Duration::from_secs(cli.stall_secs),
            trusted_proxies: TrustedProxies::parse(&trusted).map_err(ConfigError::Proxy)?,
            downloads_dir: cli
                .downloads_dir
                .clone()
                .filter(|d| !d.as_os_str().is_empty()),
            telemetry_dir: cli
                .telemetry_dir
                .clone()
                .filter(|d| !d.as_os_str().is_empty()),
            github_repo: cli.github_repo.clone(),
            github_token: cli.github_token.clone().filter(|s| !s.trim().is_empty()),
            #[cfg(feature = "testing")]
            probe: None,
        })
    }
}

/// The address to probe from `Healthcheck`: the bind port on loopback.
pub fn probe_addr(bind: SocketAddr) -> SocketAddr {
    SocketAddr::new(IpAddr::from([127, 0, 0, 1]), bind.port())
}
