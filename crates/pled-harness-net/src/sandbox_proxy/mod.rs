//! Domain-filtering HTTP proxy for sandboxed commands (`network = allowlist`).
//!
//! On Unix a relay forwards the sandbox's loopback traffic to a per-session
//! Unix socket. On Windows the proxy listens directly on an ephemeral IPv4
//! loopback port; the OS runner supplies the proxy environment. The proxy speaks
//! just enough HTTP: `CONNECT host:port` (HTTPS and anything tunnelled; the bytes are
//! never inspected, no TLS interception) and absolute-form `http://` requests
//! (one request per connection). The host must match the [`Allowlist`], the
//! port must be allowed (80 and 443 by default), and the name must not resolve
//! to loopback, link-local or unspecified addresses (DNS rebinding into the
//! daemon's host).
//!
//! Bounds: at most `max_connections` at once (the rest get `503`), a request
//! head of at most 16 KiB within `header_timeout`, `connect_timeout` upstream,
//! and a connection with no traffic in either direction for `idle_timeout` is
//! closed. Refusals are kept in a [`DenialLog`] of at most [`MAX_DENIALS`]
//! distinct host:port pairs (and logged once each), so a loop hammering a
//! blocked host costs nothing.

mod allow;
mod head;
pub(crate) mod relay;
mod server;

pub use allow::Allowlist;
pub use server::{Denial, DenialLog, MAX_DENIALS, ProxyConfig, SandboxProxy};

pub(crate) const DEFAULT_IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);
pub(crate) const DEFAULT_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

#[cfg(test)]
mod allow_tests;
#[cfg(test)]
mod head_tests;
#[cfg(test)]
mod relay_tests;
#[cfg(all(test, unix))]
mod server_tests;
#[cfg(all(test, windows))]
mod windows_tests;
