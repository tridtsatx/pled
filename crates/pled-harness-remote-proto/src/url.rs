//! Pure validators for relay URLs, client remote URLs, and loopback listener addresses.

use std::net::{Ipv6Addr, SocketAddr};

use crate::REMOTE_RELAY_URL_MAX_CHARS;

/// Whether `url` is a relay address Pled Harness accepts: `wss://host[:port][/path]`, or
/// `ws://` for a loopback host (tests, a relay on the same machine). No query, no
/// fragment, no credentials, no backslashes, no leading/trailing whitespace.
pub fn validate_relay_url(url: &str) -> Result<(), String> {
    if url.is_empty() {
        return Err("empty relay URL".to_string());
    }
    if url.chars().count() > REMOTE_RELAY_URL_MAX_CHARS {
        return Err(format!(
            "relay URL longer than {REMOTE_RELAY_URL_MAX_CHARS} characters"
        ));
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("relay URL contains whitespace".to_string());
    }
    if url.contains('\\') {
        return Err("relay URL contains backslash".to_string());
    }
    let (secure, rest) = if let Some(rest) = url.strip_prefix("wss://") {
        (true, rest)
    } else if let Some(rest) = url.strip_prefix("ws://") {
        (false, rest)
    } else {
        return Err("relay URL must start with wss://".to_string());
    };
    if rest.contains(['?', '#', '@']) {
        return Err("relay URL takes no query, fragment or credentials".to_string());
    }
    let authority = rest.split('/').next().unwrap_or("");
    let (host, bracketed_ipv6) = if let Some(bracketed) = authority.strip_prefix('[') {
        let Some((inner, tail)) = bracketed.split_once(']') else {
            return Err("relay URL has unclosed IPv6 bracket".to_string());
        };
        if let Some(port) = tail.strip_prefix(':') {
            if !valid_port(port) {
                return Err("relay URL has invalid port".to_string());
            }
        } else if !tail.is_empty() {
            return Err("relay URL has invalid IPv6 authority".to_string());
        }
        if inner.parse::<Ipv6Addr>().is_err() {
            return Err("relay URL has invalid IPv6 host".to_string());
        }
        (inner, true)
    } else {
        if authority.contains(['[', ']']) {
            return Err("relay URL has malformed brackets".to_string());
        }
        let host = match authority.rsplit_once(':') {
            Some((host, port)) => {
                if !valid_port(port) {
                    return Err("relay URL has invalid port".to_string());
                }
                host
            }
            None => authority,
        };
        if host.contains(':') {
            return Err("relay URL has unbracketed IPv6 host".to_string());
        }
        (host, false)
    };
    if host.is_empty() {
        return Err("relay URL has no host".to_string());
    }
    if !bracketed_ipv6 && !valid_dns_or_ipv4_host(host) {
        return Err("relay URL has invalid host".to_string());
    }
    if !secure {
        let allowed = if bracketed_ipv6 {
            host == "::1"
        } else {
            matches!(host, "localhost" | "127.0.0.1")
        };
        if !allowed {
            return Err("ws:// is for loopback only; use wss://".to_string());
        }
    }
    Ok(())
}

/// Whether `url` is a remote endpoint accepted by clients: any valid relay URL
/// ([`validate_relay_url`]), or a strict loopback `tcp://(127.0.0.1|localhost|[::1]):<port>`
/// with explicit port `1..=65535` and no path, query, fragment, credentials, whitespace,
/// or backslashes.
pub fn validate_remote_url(url: &str) -> Result<(), String> {
    let Some(rest) = url.strip_prefix("tcp://") else {
        return validate_relay_url(url);
    };
    if url.chars().count() > REMOTE_RELAY_URL_MAX_CHARS {
        return Err(format!(
            "remote URL longer than {REMOTE_RELAY_URL_MAX_CHARS} characters"
        ));
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("remote URL contains whitespace".to_string());
    }
    if url.contains('\\') {
        return Err("remote URL contains backslash".to_string());
    }
    if rest.contains(['/', '?', '#', '@']) {
        return Err("tcp:// remote URL takes no path, query, fragment or credentials".to_string());
    }
    let port = rest
        .strip_prefix("[::1]:")
        .or_else(|| rest.strip_prefix("127.0.0.1:"))
        .or_else(|| rest.strip_prefix("localhost:"))
        .ok_or_else(|| {
            "tcp:// remote URL must use loopback host (127.0.0.1, localhost or [::1]) with explicit port"
                .to_string()
        })?;
    if !valid_port(port) {
        return Err("tcp:// remote URL has invalid port".to_string());
    }
    Ok(())
}

/// Validate a `[remote].local_listen` socket address: must parse as a loopback
/// `SocketAddr` (`127.0.0.0/8` or `::1`), with port `0..=65535` allowed so callers
/// can bind an ephemeral port such as `127.0.0.1:0`.
pub fn validate_local_listen(addr: &str) -> Result<SocketAddr, &'static str> {
    if addr.is_empty() {
        return Err("empty local_listen address");
    }
    if addr.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("local_listen address contains whitespace");
    }
    let parsed: SocketAddr = addr
        .parse()
        .map_err(|_| "local_listen must be a socket address with port (e.g. 127.0.0.1:0)")?;
    if !parsed.ip().is_loopback() {
        return Err("local_listen must use a loopback IP address");
    }
    Ok(parsed)
}

fn valid_port(port: &str) -> bool {
    !port.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit())
        && port.parse::<u16>().is_ok_and(|p| p > 0)
}

fn valid_dns_or_ipv4_host(host: &str) -> bool {
    !host.starts_with('.')
        && !host.ends_with('.')
        && !host.contains("..")
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
}

#[cfg(test)]
#[path = "url_tests.rs"]
mod url_tests;
