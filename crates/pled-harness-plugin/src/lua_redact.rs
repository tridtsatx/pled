//! Redaction helpers for plugin config values and log messages.

use serde_json::Value;

const REDACTED: &str = "[REDACTED]";

/// Truncates `text` to at most `max_bytes` bytes on a UTF-8 char boundary.
pub(crate) fn truncate_utf8(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

/// Whether a config/env key name denotes a credential or secret.
pub(crate) fn is_sensitive_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    let last = lower.rsplit(['.', '/', ':']).next().unwrap_or(&lower);
    if matches!(last, "key" | "auth" | "pass" | "pwd") {
        return true;
    }
    if last.ends_with("_key") || last.ends_with("-key") {
        return true;
    }
    [
        "token",
        "secret",
        "password",
        "passwd",
        "api_key",
        "apikey",
        "access_key",
        "private_key",
        "signing_key",
        "credential",
        "authorization",
        "cookie",
        "bearer",
    ]
    .iter()
    .any(|needle| last.contains(needle))
}

/// Redacts sensitive keys and secret-looking string values recursively.
pub(crate) fn redact_config_value(key: &str, value: &Value) -> Value {
    if is_sensitive_key(key) {
        return Value::String(REDACTED.to_string());
    }
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k.clone(), redact_config_value(k, v));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| redact_config_value(key, item))
                .collect(),
        ),
        Value::String(s) => Value::String(redact_secret_text(s)),
        Value::Null | Value::Bool(_) | Value::Number(_) => value.clone(),
    }
}

/// Redacts common credential patterns inside free-form log/config text
/// without altering ordinary strings.
pub(crate) fn redact_secret_text(input: &str) -> String {
    let step1 = redact_key_value_secrets(input);
    let step2 = redact_bearer_tokens(&step1);
    redact_known_token_prefixes(&step2)
}

fn redact_key_value_secrets(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        if is_ident_char(ch) && (i == 0 || !is_prev_ident_byte(bytes[i - 1])) {
            let start = i;
            while i < bytes.len() && is_ident_byte(bytes[i]) {
                i += 1;
            }
            let ident = &input[start..i];
            if is_sensitive_key(ident) {
                let mut j = i;
                while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                    j += 1;
                }
                if j < bytes.len() && matches!(bytes[j], b'=' | b':') {
                    let sep_end = j + 1;
                    out.push_str(&input[start..sep_end]);
                    j = sep_end;
                    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                        out.push(bytes[j] as char);
                        j += 1;
                    }
                    if j < bytes.len() && matches!(bytes[j], b'"' | b'\'') {
                        let quote = bytes[j];
                        out.push(quote as char);
                        j += 1;
                        while j < bytes.len() && bytes[j] != quote {
                            j += 1;
                        }
                        out.push_str(REDACTED);
                        if j < bytes.len() && bytes[j] == quote {
                            out.push(quote as char);
                            j += 1;
                        }
                        i = j;
                        continue;
                    }
                    let val_start = j;
                    while j < bytes.len()
                        && !matches!(bytes[j], b' ' | b'\t' | b'\n' | b'\r' | b',' | b';' | b')')
                    {
                        j += 1;
                    }
                    if j > val_start {
                        out.push_str(REDACTED);
                    }
                    i = j;
                    continue;
                }
            }
            out.push_str(ident);
        } else {
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn redact_bearer_tokens(input: &str) -> String {
    let bytes = input.as_bytes();
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        if lower[i..].starts_with("bearer ") && (i == 0 || !is_prev_ident_byte(bytes[i - 1])) {
            out.push_str(&input[i..i + 7]);
            i += 7;
            while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
                out.push(bytes[i] as char);
                i += 1;
            }
            let tok_start = i;
            while i < bytes.len()
                && !matches!(
                    bytes[i],
                    b' ' | b'\t' | b'\n' | b'\r' | b',' | b';' | b'"' | b'\'' | b')'
                )
            {
                i += 1;
            }
            if i > tok_start {
                out.push_str(REDACTED);
            }
            continue;
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_known_token_prefixes(input: &str) -> String {
    const PREFIXES: &[(&str, usize)] = &[
        ("sk-", 16),
        ("ghp_", 16),
        ("gho_", 16),
        ("ghu_", 16),
        ("ghs_", 16),
        ("AKIA", 16),
    ];
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        let mut matched = false;
        if i == 0 || !is_prev_ident_byte(bytes[i - 1]) {
            for &(prefix, min_tail) in PREFIXES {
                if input[i..].starts_with(prefix) {
                    let tail_start = i + prefix.len();
                    let mut j = tail_start;
                    while j < bytes.len() && is_token_byte(bytes[j]) {
                        j += 1;
                    }
                    if j - tail_start >= min_tail {
                        out.push_str(REDACTED);
                        i = j;
                        matched = true;
                        break;
                    }
                }
            }
        }
        if matched {
            continue;
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-')
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

fn is_prev_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}
