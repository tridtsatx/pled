//! Networking for Pled Harness's own HTTP clients: proxy settings (HTTP, HTTPS,
//! SOCKS5, SOCKS5H, the environment's `*_PROXY`/`NO_PROXY`), encrypted DNS
//! ([`dns`]), per-host HTTP/2 → HTTP/1.1 fallback ([`http1_hosts`]), connection
//! pre-warming ([`HttpClient::prewarm`]), and the process-wide policy the
//! daemon installs ([`runtime`]).
//!
//! Every client built through [`client_builder`] / [`HttpClient::build`] after
//! [`runtime::install`] shares that policy. Names are resolved by Pled Harness only
//! for what Pled Harness itself connects to: an HTTP or `socks5h` proxy resolves the
//! target itself, so the encrypted resolver only ever sees the proxy's own name
//! (or, for `socks5`, the target, which that scheme asks the client to resolve).

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

use std::fmt;
use std::str::FromStr;

mod body;
mod client;
pub mod dns;
pub mod http1_hosts;
pub mod runtime;
mod state_file;
mod tls;

pub use body::{
    MAX_CATALOG_BODY_BYTES, MAX_ERROR_BODY_BYTES, MAX_JSON_BODY_BYTES, ReadBodyError,
    read_body_capped, read_body_capped_with_timeout, read_error_text, read_error_text_with_timeout,
};
pub use client::{ClientError, HttpClient};
pub use http1_hosts::StallWatch;
pub use runtime::{NetworkPaths, note_network_error, resolve_host};
pub use tls::ws_tls_config;

#[cfg(test)]
#[path = "proxy_tests.rs"]
mod proxy_tests;

/// Accepted proxy URL schemes.
const ACCEPTED_SCHEMES: &[&str] = &["http", "https", "socks5", "socks5h"];

/// Errors produced when parsing proxy settings or configuring HTTP clients.
#[derive(Debug, thiserror::Error)]
pub enum ProxyError {
    #[error("invalid proxy URL '{value}': {reason}")]
    InvalidUrl { value: String, reason: String },
    #[error(
        "unsupported proxy scheme '{scheme}' in '{value}' (expected http, https, socks5, or socks5h)"
    )]
    UnsupportedScheme { scheme: String, value: String },
    #[error("failed to configure proxy for '{proxy}': {source}")]
    ClientBuilder {
        proxy: String,
        #[source]
        source: reqwest::Error,
    },
}

/// Parsed proxy URL with scheme, host, port, and optional credentials.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyUrl {
    pub scheme: String,
    pub host: String,
    pub port: Option<u16>,
    pub username: Option<String>,
    pub password: Option<String>,
    url: url::Url,
}

impl ProxyUrl {
    /// Parse a proxy URL string.
    pub fn parse(raw: &str) -> Result<Self, ProxyError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(ProxyError::InvalidUrl {
                value: raw.to_string(),
                reason: "empty proxy URL".to_string(),
            });
        }

        let parsed = url::Url::parse(trimmed).map_err(|e| ProxyError::InvalidUrl {
            value: raw.to_string(),
            reason: e.to_string(),
        })?;

        let scheme = parsed.scheme().to_ascii_lowercase();
        if !ACCEPTED_SCHEMES.contains(&scheme.as_str()) {
            return Err(ProxyError::UnsupportedScheme {
                scheme,
                value: raw.to_string(),
            });
        }

        let host = parsed.host_str().ok_or_else(|| ProxyError::InvalidUrl {
            value: raw.to_string(),
            reason: "missing host in proxy URL".to_string(),
        })?;
        if host.is_empty() {
            return Err(ProxyError::InvalidUrl {
                value: raw.to_string(),
                reason: "empty host in proxy URL".to_string(),
            });
        }
        let host = host.to_string();

        let port = parsed.port();
        let username = if parsed.username().is_empty() {
            None
        } else {
            Some(parsed.username().to_string())
        };
        let password = parsed.password().map(ToString::to_string);

        Ok(Self {
            scheme,
            host,
            port,
            username,
            password,
            url: parsed,
        })
    }

    /// Return the proxy URL as a string slice.
    pub fn as_str(&self) -> &str {
        self.url.as_str()
    }

    /// Return a reference to the parsed [`url::Url`].
    pub fn url(&self) -> &url::Url {
        &self.url
    }
}

impl fmt::Display for ProxyUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ProxyUrl {
    type Err = ProxyError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// Resolved proxy configuration for a provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProxySetting {
    /// Inherit proxy settings from the environment (HTTP_PROXY / HTTPS_PROXY / ALL_PROXY).
    Inherit,
    /// Suppress all proxies, including environment variables (`.no_proxy()`).
    Disabled,
    /// Explicitly configured proxy URL (ignores `NO_PROXY`).
    Explicit(ProxyUrl),
}

impl ProxySetting {
    /// Parse raw configuration value:
    /// - `None` (key absent) -> `Inherit`
    /// - `"none"` (case-insensitive) -> `Disabled`
    /// - anything else parsed as a URL -> `Explicit`
    pub fn parse(raw: Option<&str>) -> Result<Self, ProxyError> {
        match raw {
            None => Ok(Self::Inherit),
            Some(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    return Err(ProxyError::InvalidUrl {
                        value: s.to_string(),
                        reason: "empty proxy configuration".to_string(),
                    });
                }
                if trimmed.eq_ignore_ascii_case("none") {
                    Ok(Self::Disabled)
                } else {
                    let url = ProxyUrl::parse(trimmed)?;
                    Ok(Self::Explicit(url))
                }
            }
        }
    }

    /// Resolve per-provider value against the global default.
    ///
    /// Precedence:
    /// - `provider` if specified (Some)
    /// - else `global` if specified (Some)
    /// - else `Inherit`
    pub fn resolve(provider: Option<&str>, global: Option<&str>) -> Result<Self, ProxyError> {
        if let Some(p) = provider {
            Self::parse(Some(p))
        } else {
            Self::parse(global)
        }
    }
}

/// Idle pooled connections are closed after this long (reqwest default: 90 s).
pub const POOL_IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// HTTP/2 PING interval while a request is in flight (detects dead peers behind NATs).
pub const HTTP2_KEEP_ALIVE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(30);
/// Set to `1` to force HTTP/1.1 for gateways that misbehave on HTTP/2.
pub const HTTP1_ONLY_ENV: &str = "PLED_HTTP1_ONLY";

/// Pool and HTTP/2 tuning shared by every client: HTTP/2 is negotiated via ALPN (falls
/// back to HTTP/1.1 on servers without it), idle sockets are dropped after 30 s, and PINGs
/// are only sent while a request is active (economy: nothing runs on an idle connection).
fn tuned(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    let builder = builder.pool_idle_timeout(POOL_IDLE_TIMEOUT);
    if http1_only_env() {
        return builder.http1_only();
    }
    builder
        .http2_keep_alive_interval(HTTP2_KEEP_ALIVE_INTERVAL)
        .http2_keep_alive_while_idle(false)
}

/// Build a `reqwest::ClientBuilder` with the proxy setting applied, the shared pool /
/// HTTP/2 tuning (see [`tuned`]), the process-wide TLS roots ([`tls`]) and, once the
/// daemon installed it, the encrypted resolver. The caller adds its own timeouts and
/// custom settings. Do not call `http1_only` on the result: the TLS handshake already
/// offers `h2`; build an HTTP/1.1 client with [`client_builder_http1`].
pub fn client_builder(setting: &ProxySetting) -> Result<reqwest::ClientBuilder, ProxyError> {
    let alpn = if http1_only_env() {
        tls::Alpn::Http1
    } else {
        tls::Alpn::H2AndHttp1
    };
    builder_with(setting, alpn)
}

/// [`client_builder`] for a client that will `http1_only()` (the HTTP/1.1 twin).
pub(crate) fn client_builder_http1(
    setting: &ProxySetting,
) -> Result<reqwest::ClientBuilder, ProxyError> {
    builder_with(setting, tls::Alpn::Http1)
}

fn http1_only_env() -> bool {
    std::env::var(HTTP1_ONLY_ENV).is_ok_and(|v| v == "1")
}

fn builder_with(
    setting: &ProxySetting,
    alpn: tls::Alpn,
) -> Result<reqwest::ClientBuilder, ProxyError> {
    let builder = match setting {
        ProxySetting::Inherit => reqwest::Client::builder(),
        ProxySetting::Disabled => reqwest::Client::builder().no_proxy(),
        ProxySetting::Explicit(proxy_url) => {
            let proxy = reqwest::Proxy::all(proxy_url.as_str()).map_err(|source| {
                ProxyError::ClientBuilder {
                    proxy: proxy_url.to_string(),
                    source,
                }
            })?;
            reqwest::Client::builder().proxy(proxy)
        }
    };
    let builder = match runtime::dns_resolver() {
        Some(resolver) => builder.dns_resolver(std::sync::Arc::new(resolver)),
        None => builder,
    };
    // Same roots, verifier and provider reqwest would build per client, shared. With
    // no usable system root the reqwest default stays (it reports it on connect).
    let builder = match tls::client_config(alpn) {
        Ok(config) => builder.use_preconfigured_tls(config),
        Err(err) => {
            log::debug!("shared TLS config unavailable, reqwest loads its own: {err}");
            builder
        }
    };
    Ok(tuned(builder))
}

/// Unix seconds now (0 if the clock is before 1970).
pub(crate) fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
