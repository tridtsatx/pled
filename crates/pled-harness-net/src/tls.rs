//! Process-wide TLS client settings: the operating system's root certificates are
//! read and parsed once, then every client shares them.
//!
//! Without this every `reqwest::Client` (one per provider, per HTTP/1.1 twin, per
//! tool) re-read the system trust store on `build()`, and the encrypted-DNS backend
//! did it once more: eight loads at start-up, each reading and parsing ~150
//! certificates. Now: one load, one `Arc` of the verifier; a client gets a clone of
//! the config (a few `Arc` bumps) with the ALPN list it needs.
//!
//! Cap: one config for the process. Invalidation: none; a changed system trust store
//! is picked up at the next daemon start (the same as before for long-lived clients).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

/// Which protocols the client offers in the TLS handshake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Alpn {
    /// `h2`, falling back to `http/1.1` (reqwest's default).
    H2AndHttp1,
    /// `http/1.1` only (the HTTP/2 stall twin, `PLED_HTTP1_ONLY`).
    Http1,
    /// None: the caller (hickory) sets its own.
    Unset,
}

impl Alpn {
    fn protocols(self) -> Vec<Vec<u8>> {
        match self {
            Alpn::H2AndHttp1 => vec![b"h2".to_vec(), b"http/1.1".to_vec()],
            Alpn::Http1 => vec![b"http/1.1".to_vec()],
            Alpn::Unset => Vec::new(),
        }
    }
}

static ROOT_LOADS: AtomicUsize = AtomicUsize::new(0);

static BASE: LazyLock<Result<Arc<rustls::ClientConfig>, String>> = LazyLock::new(load);

/// How often the system trust store was read in this process (1 once used).
#[cfg(test)]
pub(crate) fn root_loads() -> usize {
    ROOT_LOADS.load(Ordering::Relaxed)
}

fn load_roots() -> Result<rustls::RootCertStore, String> {
    let mut roots = rustls::RootCertStore::empty();
    #[cfg(target_os = "android")]
    {
        if std::env::var_os("SSL_CERT_FILE").is_some_and(|v| !v.is_empty())
            || std::env::var_os("SSL_CERT_DIR").is_some_and(|v| !v.is_empty())
        {
            let loaded = rustls_native_certs::load_native_certs();
            roots.add_parsable_certificates(loaded.certs);
        }
        if roots.is_empty() {
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        }
        Ok(roots)
    }
    #[cfg(not(target_os = "android"))]
    {
        let loaded = rustls_native_certs::load_native_certs();
        let (_, ignored) = roots.add_parsable_certificates(loaded.certs);
        if roots.is_empty() {
            let errors: Vec<String> = loaded.errors.iter().map(ToString::to_string).collect();
            return Err(format!(
                "no system root certificates ({ignored} unparsable; {})",
                errors.join("; ")
            ));
        }
        Ok(roots)
    }
}

fn load() -> Result<Arc<rustls::ClientConfig>, String> {
    ROOT_LOADS.fetch_add(1, Ordering::Relaxed);
    let roots = load_roots()?;
    // `ring` is kept intentionally for static musl, Android, and Windows xwin builds without
    // aws-lc-sys's CMake/NASM toolchain.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map(|builder| Arc::new(builder.with_root_certificates(roots).with_no_client_auth()))
        .map_err(|err| format!("TLS setup failed: {err}"))
}

/// A config sharing the process-wide roots, offering `alpn`. `Err` when the system
/// has no usable root certificate (callers then keep their own default).
pub(crate) fn client_config(alpn: Alpn) -> Result<rustls::ClientConfig, String> {
    let base = BASE.as_ref().map_err(Clone::clone)?;
    let mut config = rustls::ClientConfig::clone(base);
    config.alpn_protocols = alpn.protocols();
    Ok(config)
}

/// Shared TLS configuration for outbound WebSocket connections (HTTP/1.1 ALPN).
pub fn ws_tls_config() -> Result<Arc<rustls::ClientConfig>, String> {
    client_config(Alpn::Http1).map(Arc::new)
}

#[cfg(test)]
#[path = "tls_tests.rs"]
mod tls_tests;
