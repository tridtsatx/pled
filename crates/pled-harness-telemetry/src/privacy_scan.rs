//! Dependency-free scanners and scrubbers for secrets, PII, paths, URLs, and session tokens.

const TOKEN_PREFIXES: &[&str] = &[
    "sk-ant-",
    "sk-or-v1-",
    "sk-proj-",
    "sk-",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "AIza",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xoxr-",
    "xoxs-",
    "AKIA",
];

const ALLOWLISTED_HOSTS: &[&str] = &[
    "pled.sh",
    "rc.pled.sh",
    "localhost",
    "127.0.0.1",
    "api.anthropic.com",
    "api.openai.com",
    "generativelanguage.googleapis.com",
    "api.deepseek.com",
    "openrouter.ai",
];

const UNIX_PATH_ROOTS: &[&str] = &[
    "/home/", "/Users/", "/root/", "/tmp/", "/var/", "/etc/", "/mnt/", "/run/",
];

const USER_PATH_ROOTS: &[&str] = &["/home/", "/Users/", "/root/"];

fn is_tok_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')
}

fn is_b64url(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')
}

fn is_word_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_path_end(b: u8) -> bool {
    b.is_ascii_whitespace()
        || matches!(
            b,
            b'"' | b'\'' | b',' | b';' | b')' | b']' | b'}' | b'>' | b':' | b'`'
        )
}

fn starts_with_ignore_ascii_case(hay: &str, needle: &str) -> bool {
    hay.get(..needle.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(needle))
}

/// Replaces `[redacted: ...]` spans produced by `SecretSet` with fixed `[REDACTED]`
/// so even custom provider labels never leave the machine.
pub(crate) fn collapse_secret_labels(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(idx) = rest.find("[redacted: ") {
        out.push_str(&rest[..idx]);
        let after = &rest[idx..];
        if let Some(end) = after.find(']') {
            out.push_str("[REDACTED]");
            rest = &after[end + 1..];
        } else {
            out.push_str("[REDACTED]");
            return out;
        }
    }
    out.push_str(rest);
    out
}

/// Detects high-confidence secrets, tokens, private keys, JWTs, or pairing codes.
/// Returns a static category label without ever echoing the matched value.
pub(crate) fn detect_secret_pattern(text: &str) -> Option<&'static str> {
    if text.contains("-----BEGIN ") && text.contains("PRIVATE KEY-----") {
        return Some("private key");
    }
    if text.contains("pled://pair/") {
        return Some("pairing code");
    }
    if has_jwt(text) {
        return Some("JWT");
    }
    if has_bearer_or_auth(text) {
        return Some("authorization header or bearer token");
    }
    if has_token_prefix(text) {
        return Some("API key / token pattern");
    }
    None
}

fn has_token_prefix(text: &str) -> bool {
    let bytes = text.as_bytes();
    for prefix in TOKEN_PREFIXES {
        let mut from = 0;
        while let Some(rel) = text[from..].find(prefix) {
            let start = from + rel;
            let boundary = start == 0 || !is_word_char(bytes[start - 1]);
            let after = &bytes[start + prefix.len()..];
            let tail_len = after.iter().take_while(|b| is_tok_char(**b)).count();
            let min_tail = if *prefix == "sk-" { 16 } else { 8 };
            if boundary && tail_len >= min_tail {
                return true;
            }
            from = start + prefix.len();
        }
    }
    false
}

fn has_jwt(text: &str) -> bool {
    let mut from = 0;
    while let Some(rel) = text[from..].find("eyJ") {
        let start = from + rel;
        let bytes = text.as_bytes();
        let boundary = start == 0 || !is_b64url(bytes[start - 1]);
        if boundary && jwt_len_at(&text[start..]).is_some() {
            return true;
        }
        from = start + 3;
    }
    false
}

fn jwt_len_at(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    if !s.starts_with("eyJ") {
        return None;
    }
    let seg1 = bytes.iter().take_while(|b| is_b64url(**b)).count();
    if seg1 < 11 || bytes.get(seg1) != Some(&b'.') {
        return None;
    }
    let rest2 = &bytes[seg1 + 1..];
    if !rest2.starts_with(b"eyJ") {
        return None;
    }
    let seg2 = rest2.iter().take_while(|b| is_b64url(**b)).count();
    if seg2 < 11 || rest2.get(seg2) != Some(&b'.') {
        return None;
    }
    let rest3 = &rest2[seg2 + 1..];
    let seg3 = rest3.iter().take_while(|b| is_b64url(**b)).count();
    (seg3 >= 8).then_some(seg1 + 1 + seg2 + 1 + seg3)
}

fn has_bearer_or_auth(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    for marker in ["bearer ", "basic "] {
        let mut from = 0;
        while let Some(rel) = lower[from..].find(marker) {
            let start = from + rel;
            let boundary = start == 0 || !is_word_char(lower.as_bytes()[start - 1]);
            let after = lower[start + marker.len()..].trim_start();
            let tok_len = after
                .bytes()
                .take_while(|b| !b.is_ascii_whitespace() && !matches!(b, b'"' | b'\'' | b','))
                .count();
            if boundary && tok_len >= 8 && !after.starts_with("[redacted") {
                return true;
            }
            from = start + marker.len();
        }
    }
    false
}

/// Checks for user-identifying absolute paths (`/home/...`, `/Users/...`, `/root/...`,
/// `C:\Users\...`, or JSON-escaped `C:\\Users\\...`).
pub(crate) fn contains_user_path(text: &str) -> bool {
    if USER_PATH_ROOTS.iter().any(|root| text.contains(root)) {
        return true;
    }
    let normalized = text.replace("\\\\", "/").replace('\\', "/");
    let lower = normalized.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    for i in 0..bytes.len().saturating_sub(8) {
        let left_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if left_ok
            && bytes[i].is_ascii_alphabetic()
            && bytes[i + 1] == b':'
            && bytes[i + 2] == b'/'
            && lower[i + 3..].starts_with("users/")
        {
            return true;
        }
    }
    false
}

pub(crate) fn contains_email(text: &str) -> bool {
    find_email_span(text, 0).is_some()
}

fn is_email_local(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_email_domain(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')
}

/// Checks for non-loopback IPv4 or IPv6 literals (ignoring version triples like `1.2.1`,
/// timestamps like `12:34:56`, bare `::`, `::1`, and Rust paths like `std::io::Error`).
pub(crate) fn contains_non_loopback_ip(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit()
            && let Some((len, ip)) = parse_ipv4_at(&text[i..])
        {
            let before_ok = i == 0 || (!bytes[i - 1].is_ascii_digit() && bytes[i - 1] != b'.');
            let after_ok = i + len >= bytes.len()
                || (!bytes[i + len].is_ascii_digit() && bytes[i + len] != b'.');
            if before_ok && after_ok && ip != "127.0.0.1" && ip != "0.0.0.0" {
                return true;
            }
            i += len;
            continue;
        }
        if (bytes[i].is_ascii_hexdigit() || bytes[i] == b':')
            && parse_non_loopback_ipv6_at(text, i).is_some()
        {
            return true;
        }
        i += 1;
    }
    false
}

fn parse_non_loopback_ipv6_at(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if start > 0 && is_word_char(bytes[start - 1]) {
        return None;
    }
    let mut end = start
        + text[start..]
            .bytes()
            .take_while(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'))
            .count();
    while end > start && bytes[end - 1] == b'.' {
        end -= 1;
    }
    if end == bytes.len() || !is_word_char(bytes[end]) {
        let cand = &text[start..end];
        let colons = cand.bytes().filter(|&b| b == b':').count();
        let has_double_colon = cand.contains("::");
        let has_hex_digit = cand.bytes().any(|b| b.is_ascii_hexdigit());
        if (colons >= 3 || has_double_colon)
            && has_hex_digit
            && (colons >= 3 || cand.bytes().any(|b| b.is_ascii_digit()))
            && let Ok(addr) = cand.parse::<std::net::Ipv6Addr>()
            && !addr.is_loopback()
            && !addr.is_unspecified()
        {
            return Some(end - start);
        }
    }
    None
}

fn parse_ipv4_at(s: &str) -> Option<(usize, &str)> {
    let end = s
        .bytes()
        .take_while(|b| b.is_ascii_digit() || *b == b'.')
        .count();
    let cand = &s[..end];
    let mut parts = cand.split('.');
    for _ in 0..4 {
        let part = parts.next()?;
        if part.is_empty() || part.len() > 3 || part.parse::<u8>().is_err() {
            return None;
        }
    }
    if parts.next().is_some() {
        return None;
    }
    Some((end, cand))
}

/// Applies all pattern-based scrubbers to one log line.
pub(crate) fn scrub_patterns(line: &str) -> String {
    let s = scrub_private_keys(line);
    let s = scrub_pairing_codes(&s);
    let s = scrub_jwts(&s);
    let s = scrub_auth_schemes(&s);
    let s = scrub_token_prefixes(&s);
    let s = scrub_urls(&s);
    let s = scrub_emails(&s);
    let s = scrub_ips(&s);
    let s = scrub_paths(&s);
    let s = scrub_sess_ids(&s);
    scrub_uuids(&s)
}

fn scrub_private_keys(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("-----BEGIN ") {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        if let Some(end_marker) = after.find("PRIVATE KEY-----") {
            out.push_str("[REDACTED_KEY]");
            rest = &after[end_marker + "PRIVATE KEY-----".len()..];
        } else {
            out.push_str("[REDACTED_KEY]");
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn scrub_pairing_codes(input: &str) -> String {
    scrub_prefix_until_ws(input, "pled://pair/", "[REDACTED_PAIRING]")
}

fn scrub_prefix_until_ws(input: &str, prefix: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(idx) = rest.find(prefix) {
        out.push_str(&rest[..idx]);
        out.push_str(replacement);
        let after = &rest[idx + prefix.len()..];
        let skip = after
            .bytes()
            .take_while(|b| !b.is_ascii_whitespace() && !matches!(b, b'"' | b'\'' | b')'))
            .count();
        rest = &after[skip..];
    }
    out.push_str(rest);
    out
}

fn scrub_jwts(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if let Some(len) = jwt_len_at(&input[i..])
            && (i == 0 || !is_b64url(input.as_bytes()[i - 1]))
        {
            out.push_str("[REDACTED_JWT]");
            i += len;
        } else if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn scrub_auth_schemes(input: &str) -> String {
    let mut cur = input.to_owned();
    for marker in ["authorization:", "bearer ", "basic "] {
        let mut out = String::with_capacity(cur.len());
        let mut i = 0;
        while i < cur.len() {
            if starts_with_ignore_ascii_case(&cur[i..], marker)
                && (i == 0 || !is_word_char(cur.as_bytes()[i - 1]))
            {
                let end_prefix = i + marker.len();
                out.push_str(&cur[i..end_prefix]);
                let after = &cur[end_prefix..];
                let ws_len = after.bytes().take_while(|b| *b == b' ').count();
                out.push_str(&after[..ws_len]);
                let tok = &after[ws_len..];
                let tok_len = tok
                    .bytes()
                    .take_while(|b| {
                        if marker == "authorization:" {
                            !matches!(b, b'\r' | b'\n' | b',' | b'"')
                        } else {
                            !b.is_ascii_whitespace() && !matches!(b, b'"' | b'\'' | b',' | b')')
                        }
                    })
                    .count();
                if tok_len > 0 {
                    out.push_str("[REDACTED]");
                    i = end_prefix + ws_len + tok_len;
                    continue;
                }
            }
            if let Some(ch) = cur[i..].chars().next() {
                out.push(ch);
                i += ch.len_utf8();
            }
        }
        cur = out;
    }
    cur
}

fn scrub_token_prefixes(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let boundary = i == 0 || !is_word_char(input.as_bytes()[i - 1]);
        let mut matched = None;
        if boundary {
            for prefix in TOKEN_PREFIXES {
                if input[i..].starts_with(prefix) {
                    let after = &input[i + prefix.len()..];
                    let tail = after.bytes().take_while(|b| is_tok_char(*b)).count();
                    let min_tail = if *prefix == "sk-" { 16 } else { 8 };
                    if tail >= min_tail {
                        matched = Some(prefix.len() + tail);
                        break;
                    }
                }
            }
        }
        if let Some(len) = matched {
            out.push_str("[REDACTED_TOKEN]");
            i += len;
        } else if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn scrub_urls(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let scheme_len = if input[i..].starts_with("https://") {
            Some(8)
        } else if input[i..].starts_with("http://") {
            Some(7)
        } else {
            None
        };
        if let Some(slen) = scheme_len {
            let url_len = input[i..]
                .bytes()
                .take_while(|b| {
                    !b.is_ascii_whitespace() && !matches!(b, b'"' | b'\'' | b')' | b'>')
                })
                .count();
            let url = &input[i..i + url_len];
            out.push_str(&url[..slen]);
            let rest = &url[slen..];
            let (authority, path_and_query) = match rest.find('/') {
                Some(idx) => (&rest[..idx], &rest[idx..]),
                None => (rest, ""),
            };
            let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
            let host = host_port
                .split(':')
                .next()
                .unwrap_or(host_port)
                .to_ascii_lowercase();
            if ALLOWLISTED_HOSTS.contains(&host.as_str()) {
                out.push_str(host_port);
            } else {
                out.push_str("<host>");
            }
            if let Some((path, _query)) = path_and_query.split_once('?') {
                out.push_str(path);
                out.push_str("?<redacted>");
            } else {
                out.push_str(path_and_query);
            }
            i += url_len;
        } else if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn scrub_emails(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if let Some((start, end)) = find_email_span(input, i) {
            out.push_str(&input[i..start]);
            out.push_str("<email>");
            i = end;
        } else {
            out.push_str(&input[i..]);
            break;
        }
    }
    out
}

const NON_EMAIL_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "svg", "gif", "rs", "ts", "tsx", "js", "jsx", "py", "go", "toml",
    "yaml", "yml", "json", "md", "lock",
];

fn is_valid_email_candidate(local: &str, domain: &str) -> bool {
    if local.is_empty()
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
        || !local.bytes().any(|b| b.is_ascii_alphanumeric())
    {
        return false;
    }
    let labels: Vec<&str> = domain.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    if labels
        .iter()
        .any(|lbl| lbl.is_empty() || lbl.starts_with('-') || lbl.ends_with('-'))
    {
        return false;
    }
    let tld = labels[labels.len() - 1];
    if !(2..=24).contains(&tld.len()) || !tld.bytes().all(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    if NON_EMAIL_EXTENSIONS.contains(&tld.to_ascii_lowercase().as_str()) {
        return false;
    }
    labels[..labels.len() - 1]
        .iter()
        .any(|lbl| lbl.bytes().any(|c| c.is_ascii_alphabetic()))
}

fn find_email_span(text: &str, from: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    for (rel, &b) in bytes[from..].iter().enumerate() {
        if b != b'@' {
            continue;
        }
        let at = from + rel;
        let mut l = at;
        while l > from && is_email_local(bytes[l - 1]) {
            l -= 1;
        }
        let mut r = at + 1;
        while r < bytes.len() && is_email_domain(bytes[r]) {
            r += 1;
        }
        if l < at && r > at + 3 && is_valid_email_candidate(&text[l..at], &text[at + 1..r]) {
            return Some((l, r));
        }
    }
    None
}

fn scrub_ips(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit()
            && let Some((len, ip)) = parse_ipv4_at(&input[i..])
        {
            let before_ok = i == 0 || (!bytes[i - 1].is_ascii_digit() && bytes[i - 1] != b'.');
            let after_ok = i + len >= bytes.len()
                || (!bytes[i + len].is_ascii_digit() && bytes[i + len] != b'.');
            if before_ok && after_ok && ip != "127.0.0.1" && ip != "0.0.0.0" {
                out.push_str("<ip>");
                i += len;
                continue;
            }
        }
        if (bytes[i].is_ascii_hexdigit() || bytes[i] == b':')
            && let Some(len) = parse_non_loopback_ipv6_at(input, i)
        {
            out.push_str("<ip>");
            i += len;
            continue;
        }
        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn scrub_paths(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let unix_match = UNIX_PATH_ROOTS
            .iter()
            .any(|root| input[i..].starts_with(root))
            && (i == 0
                || bytes[i - 1].is_ascii_whitespace()
                || matches!(bytes[i - 1], b'"' | b'\'' | b'=' | b'(' | b':'));
        let win_match = (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && i + 3 <= bytes.len()
            && bytes[i].is_ascii_alphabetic()
            && bytes[i + 1] == b':'
            && matches!(bytes[i + 2], b'\\' | b'/');
        if unix_match || win_match {
            let len = input[i..].bytes().take_while(|b| !is_path_end(*b)).count();
            let segment = &input[i..i + len];
            if segment.starts_with("crates/pled-harness") {
                out.push_str(segment);
            } else {
                out.push_str("<path>");
            }
            i += len;
        } else if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn scrub_sess_ids(input: &str) -> String {
    scrub_prefix_with_chars(input, "sess_", "<id>", is_tok_char)
}

fn scrub_prefix_with_chars(
    input: &str,
    prefix: &str,
    replacement: &str,
    pred: fn(u8) -> bool,
) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(idx) = rest.find(prefix) {
        out.push_str(&rest[..idx]);
        out.push_str(replacement);
        let after = &rest[idx + prefix.len()..];
        let skip = after.bytes().take_while(|b| pred(*b)).count();
        rest = &after[skip..];
    }
    out.push_str(rest);
    out
}

fn scrub_uuids(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if i + 36 <= bytes.len() && is_uuid(&bytes[i..i + 36]) {
            out.push_str("<id>");
            i += 36;
        } else if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn is_uuid(b: &[u8]) -> bool {
    const GROUPS: [usize; 5] = [8, 4, 4, 4, 12];
    let mut pos = 0;
    for (idx, len) in GROUPS.iter().enumerate() {
        if idx > 0 {
            if b.get(pos) != Some(&b'-') {
                return false;
            }
            pos += 1;
        }
        if !b[pos..pos + len].iter().all(|c| c.is_ascii_hexdigit()) {
            return false;
        }
        pos += len;
    }
    true
}
