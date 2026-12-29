//! URL validation, well-known endpoint construction, and `WWW-Authenticate` parsing.

use reqwest::Url;

/// Parsed `Bearer` parameters from a `WWW-Authenticate` HTTP response header.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WwwAuthenticateChallenge {
    pub resource_metadata: Option<String>,
    pub scope: Option<String>,
    pub error: Option<String>,
    pub error_description: Option<String>,
}

/// Validate an OAuth endpoint or metadata URL.
///
/// Permits `https://` URLs anywhere and `http://` URLs only for loopback hosts
/// (`localhost`, IPv4 loopback, or IPv6 loopback). Rejects userinfo and fragments.
pub fn validate_oauth_url(raw: &str) -> Result<Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("OAuth URL must not be empty".to_string());
    }
    let parsed = Url::parse(trimmed).map_err(|e| format!("invalid OAuth URL '{trimmed}': {e}"))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(format!("OAuth URL must not contain userinfo: '{trimmed}'"));
    }
    if parsed.fragment().is_some() {
        return Err(format!(
            "OAuth URL must not contain a fragment: '{trimmed}'"
        ));
    }

    match parsed.scheme() {
        "https" => {}
        "http" if is_loopback_host(&parsed) => {}
        "http" => {
            return Err(format!(
                "insecure HTTP OAuth URL is only allowed for loopback hosts: '{trimmed}'"
            ));
        }
        other => {
            return Err(format!(
                "unsupported OAuth URL scheme '{other}' in '{trimmed}' (expected https or loopback http)"
            ));
        }
    }

    if parsed.host().is_none() {
        return Err(format!("OAuth URL is missing host: '{trimmed}'"));
    }

    Ok(parsed)
}

fn is_loopback_host(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return ip.is_loopback();
    }
    let trimmed = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    if let Ok(ip) = trimmed.parse::<std::net::Ipv6Addr>() {
        return ip.is_loopback();
    }
    false
}

/// Canonical origin (`scheme://host[:port]`) for a parsed URL.
pub fn canonical_origin(url: &Url) -> String {
    url.origin().ascii_serialization()
}

/// Default RFC 8707 resource identifier for an MCP server URL (without fragment).
pub fn default_resource_url(server_url: &Url) -> String {
    let mut copy = server_url.clone();
    copy.set_fragment(None);
    copy.into()
}

/// Build RFC 9728 §3.1 Protected Resource Metadata candidate URLs in probe order.
pub fn protected_resource_well_known_urls(server_url: &Url) -> Vec<String> {
    let origin = canonical_origin(server_url);
    let path = server_url.path().trim_end_matches('/');
    if path.is_empty() {
        vec![format!("{origin}/.well-known/oauth-protected-resource")]
    } else {
        vec![
            format!("{origin}/.well-known/oauth-protected-resource{path}"),
            format!("{origin}/.well-known/oauth-protected-resource"),
        ]
    }
}

/// Build RFC 8414 §3.1 Authorization Server Metadata candidate URLs (+ OIDC fallback).
pub fn authorization_server_well_known_urls(issuer: &Url) -> Vec<String> {
    let origin = canonical_origin(issuer);
    let path = issuer.path().trim_end_matches('/');
    if path.is_empty() {
        vec![
            format!("{origin}/.well-known/oauth-authorization-server"),
            format!("{origin}/.well-known/openid-configuration"),
        ]
    } else {
        vec![
            format!("{origin}/.well-known/oauth-authorization-server{path}"),
            format!("{origin}/.well-known/openid-configuration{path}"),
            format!("{origin}{path}/.well-known/openid-configuration"),
        ]
    }
}

/// Parse a `WWW-Authenticate` header value (or comma-joined header values) for
/// `Bearer` challenge parameters such as `resource_metadata` and `scope`.
pub fn parse_www_authenticate(header_value: &str) -> WwwAuthenticateChallenge {
    let mut challenge = WwwAuthenticateChallenge::default();
    let bytes = header_value.as_bytes();
    let mut pos = 0usize;

    while pos < bytes.len() {
        pos = skip_ws_and_commas(bytes, pos);
        if pos >= bytes.len() {
            break;
        }
        let scheme_start = pos;
        while pos < bytes.len() && is_token_char(bytes[pos]) {
            pos += 1;
        }
        if pos == scheme_start {
            pos += 1;
            continue;
        }
        let scheme = &header_value[scheme_start..pos];
        let is_bearer = scheme.eq_ignore_ascii_case("bearer");

        while pos < bytes.len() {
            pos = skip_ws(bytes, pos);
            if pos >= bytes.len() {
                break;
            }
            if bytes[pos] == b',' {
                pos += 1;
                continue;
            }
            let key_start = pos;
            while pos < bytes.len() && is_token_char(bytes[pos]) {
                pos += 1;
            }
            if pos == key_start {
                pos += 1;
                continue;
            }
            let after_key = skip_ws(bytes, pos);
            if after_key >= bytes.len() || bytes[after_key] != b'=' {
                // Encountered the next auth scheme name (e.g. `Basic ..., Bearer ...`).
                pos = key_start;
                break;
            }
            let key = &header_value[key_start..pos];
            pos = skip_ws(bytes, after_key + 1);
            let value = if pos < bytes.len() && bytes[pos] == b'"' {
                let (val, next) = read_quoted_string(header_value, pos);
                pos = next;
                val
            } else {
                let val_start = pos;
                while pos < bytes.len() && bytes[pos] != b',' && !bytes[pos].is_ascii_whitespace() {
                    pos += 1;
                }
                header_value[val_start..pos].to_string()
            };

            if is_bearer {
                match key.to_ascii_lowercase().as_str() {
                    "resource_metadata" if !value.is_empty() => {
                        challenge.resource_metadata = Some(value);
                    }
                    "scope" if !value.is_empty() => challenge.scope = Some(value),
                    "error" if !value.is_empty() => challenge.error = Some(value),
                    "error_description" if !value.is_empty() => {
                        challenge.error_description = Some(value);
                    }
                    _ => {}
                }
            }
        }
    }

    challenge
}

fn skip_ws(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    pos
}

fn skip_ws_and_commas(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && (bytes[pos].is_ascii_whitespace() || bytes[pos] == b',') {
        pos += 1;
    }
    pos
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

fn read_quoted_string(input: &str, start: usize) -> (String, usize) {
    let mut out = String::new();
    let mut chars = input[start + 1..].char_indices();
    while let Some((rel, ch)) = chars.next() {
        if ch == '\\' {
            if let Some((_, escaped)) = chars.next() {
                out.push(escaped);
            } else {
                return (out, input.len());
            }
        } else if ch == '"' {
            return (out, start + 1 + rel + ch.len_utf8());
        } else {
            out.push(ch);
        }
    }
    (out, input.len())
}

/// Pure-Rust RFC 3986 percent-encoder for form bodies and query parameters.
pub fn urlencode(input: &str) -> String {
    let mut encoded = String::with_capacity(input.len() * 3 / 2);
    for b in input.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(b as char);
            }
            _ => {
                use std::fmt::Write;
                let _ = write!(encoded, "%{b:02X}");
            }
        }
    }
    encoded
}

#[cfg(test)]
#[path = "url_tests.rs"]
mod url_tests;
