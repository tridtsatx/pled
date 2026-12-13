//! Turn- and notice-error parser shared across Pled Harness frontends.
//!
//! Strips wrapped `turn failed: request failed: request failed (NNN):` chains,
//! extracts human messages from JSON error payloads, and classifies common
//! failure families (unavailable/deprecated models, auth, rate limits, network).

use pled_harness_i18n::t;

/// Coarse failure category derived from an error wrapper, HTTP status, or message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    ModelUnavailable,
    RegionBlocked,
    Auth,
    RateLimit,
    Network,
    Other,
}

/// What a headline is about, so a consumer can tell an HTTP headline from an
/// auth one without reading its (localized) text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadlineKind {
    /// The bare `turn failed`.
    Plain,
    /// `turn failed` plus a classified family.
    Tagged(ErrorKind),
    /// `turn failed` plus the HTTP status.
    Http,
}

/// Structured summary produced by [`format_turn_error`] / [`format_error`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorSummary {
    pub headline: String,
    pub headline_kind: HeadlineKind,
    pub status: Option<u16>,
    pub detail: String,
    pub kind: ErrorKind,
    /// Actionable next step for the user when the detail does not already carry one.
    pub hint: Option<String>,
}

#[derive(Clone, Copy)]
enum HeadlineTag {
    RegionBlocked,
    Auth,
    RateLimit,
    Network,
    Config,
    ContentPolicy,
    ContextLength,
    Rejected,
    Malformed,
}

impl HeadlineTag {
    fn kind(self) -> HeadlineKind {
        HeadlineKind::Tagged(match self {
            Self::RegionBlocked => ErrorKind::RegionBlocked,
            Self::Auth => ErrorKind::Auth,
            Self::RateLimit => ErrorKind::RateLimit,
            Self::Network => ErrorKind::Network,
            Self::Config
            | Self::ContentPolicy
            | Self::ContextLength
            | Self::Rejected
            | Self::Malformed => ErrorKind::Other,
        })
    }

    fn format(self, sep: &str) -> String {
        match self {
            Self::RegionBlocked => t!("app-error-turn-failed-region-blocked", sep = sep),
            Self::Auth => t!("app-error-turn-failed-auth", sep = sep),
            Self::RateLimit => t!("app-error-turn-failed-rate-limit", sep = sep),
            Self::Network => t!("app-error-turn-failed-network", sep = sep),
            Self::Config => t!("app-error-turn-failed-config", sep = sep),
            Self::ContentPolicy => t!("app-error-turn-failed-content-policy", sep = sep),
            Self::ContextLength => t!("app-error-turn-failed-context-length", sep = sep),
            Self::Rejected => t!("app-error-turn-failed-rejected", sep = sep),
            Self::Malformed => t!("app-error-turn-failed-malformed", sep = sep),
        }
    }
}

/// Localize at the client, not in the daemon: a saved failure can be opened
/// in another language, and `pled run` receives the unwrapped turn error.
pub fn context_length_hint(message: &str) -> Option<String> {
    let inner = strip_wrapper_chain(message);
    let error = inner
        .strip_prefix("fusion implementer (")
        .and_then(|s| s.split_once(") failed: "))
        .map_or(inner, |(_, error)| error);
    strip_prefix_ci(error, "context length exceeded:").map(|_| t!("app-error-context-length-hint"))
}

/// Format an arbitrary error notice using `" · "` between headline parts.
pub fn format_error(text: &str) -> ErrorSummary {
    format_turn_error(text, " · ")
}

/// `turn failed: <ProviderError Display>` → [`ErrorSummary`]. Known provider
/// prefixes map to a `turn failed{dot_sep}<kind>` headline; anything else under
/// the wrapper keeps `Turn failed` and the rest as `detail`. Text without the
/// wrapper takes its own `: `-separated prefix (or first line) as `headline`.
pub fn format_turn_error(text: &str, dot_sep: &str) -> ErrorSummary {
    let t = text.trim();

    if let Some(after_turn) = strip_prefix_ci(t, "turn failed:") {
        let inner = strip_wrapper_chain(after_turn);
        if inner.is_empty() {
            return ErrorSummary {
                headline: t!("app-error-turn-failed"),
                headline_kind: HeadlineKind::Plain,
                status: None,
                detail: String::new(),
                kind: ErrorKind::Other,
                hint: None,
            };
        }

        for (prefix, tag, kind) in [
            (
                "region blocked:",
                HeadlineTag::RegionBlocked,
                ErrorKind::RegionBlocked,
            ),
            ("authentication failed:", HeadlineTag::Auth, ErrorKind::Auth),
            (
                "rate limited:",
                HeadlineTag::RateLimit,
                ErrorKind::RateLimit,
            ),
            ("overloaded:", HeadlineTag::RateLimit, ErrorKind::RateLimit),
            ("transport:", HeadlineTag::Network, ErrorKind::Network),
            ("configuration:", HeadlineTag::Config, ErrorKind::Other),
            (
                "blocked by content policy:",
                HeadlineTag::ContentPolicy,
                ErrorKind::Other,
            ),
            (
                "context length exceeded:",
                HeadlineTag::ContextLength,
                ErrorKind::Other,
            ),
            ("request rejected:", HeadlineTag::Rejected, ErrorKind::Other),
            (
                "malformed response:",
                HeadlineTag::Malformed,
                ErrorKind::Other,
            ),
        ] {
            if let Some(rest) = strip_prefix_ci(inner, prefix) {
                let raw_body = strip_wrapper_chain(rest);
                let detail = extract_json_message(raw_body);
                let status = leading_status_code(&detail);
                let kind = classify_kind(raw_body, &detail, status, kind);
                let effective_tag = if kind == ErrorKind::RegionBlocked {
                    HeadlineTag::RegionBlocked
                } else {
                    tag
                };
                let hint = context_length_hint(inner).or_else(|| hint_for(kind, &detail));
                return ErrorSummary {
                    headline: effective_tag.format(dot_sep),
                    headline_kind: effective_tag.kind(),
                    status,
                    detail,
                    kind,
                    hint,
                };
            }
        }

        // `request failed (NNN): <body>` — peel any chained `request failed (NNN):`
        // wrappers and keep the innermost status code and body.
        if let Some((code_str, status, rest_body)) = strip_request_failed_status_chain(inner) {
            let detail = extract_json_message(rest_body);
            let kind = classify_kind(rest_body, &detail, Some(status), ErrorKind::Other);
            let (headline, headline_kind) = if kind == ErrorKind::RegionBlocked {
                let tag = HeadlineTag::RegionBlocked;
                (tag.format(dot_sep), tag.kind())
            } else {
                (
                    t!("app-error-turn-failed-http", sep = dot_sep, code = code_str),
                    HeadlineKind::Http,
                )
            };
            let hint = hint_for(kind, &detail);
            return ErrorSummary {
                headline,
                headline_kind,
                status: Some(status),
                detail,
                kind,
                hint,
            };
        }

        // `stream idle for Ns` / `no response from <provider>: ...` — timeout errors without a prefix colon.
        if let Some(rest) = strip_prefix_ci(inner, "stream idle") {
            let detail = rest.trim().to_string();
            return ErrorSummary {
                headline: t!("app-error-turn-failed-timeout", sep = dot_sep),
                headline_kind: HeadlineKind::Tagged(ErrorKind::Network),
                status: None,
                detail,
                kind: ErrorKind::Network,
                hint: None,
            };
        }
        if strip_prefix_ci(inner, "no response from ").is_some() {
            return ErrorSummary {
                headline: t!("app-error-turn-failed-timeout", sep = dot_sep),
                headline_kind: HeadlineKind::Tagged(ErrorKind::Network),
                status: None,
                detail: inner.to_string(),
                kind: ErrorKind::Network,
                hint: None,
            };
        }

        let detail = extract_json_message(inner);
        let kind = classify_kind(inner, &detail, None, ErrorKind::Other);
        let (headline, headline_kind) = if kind == ErrorKind::RegionBlocked {
            let tag = HeadlineTag::RegionBlocked;
            (tag.format(dot_sep), tag.kind())
        } else {
            (t!("app-error-turn-failed"), HeadlineKind::Plain)
        };
        let hint = context_length_hint(inner).or_else(|| hint_for(kind, &detail));
        return ErrorSummary {
            headline,
            headline_kind,
            status: None,
            detail,
            kind,
            hint,
        };
    }

    // No wrapper: the text's own label-like prefix is the headline, else its
    // first line. `foo: bar` splits; `http://x broke` does not.
    let (first, rest) = match t.split_once('\n') {
        Some((f, r)) => (f, r),
        None => (t, ""),
    };
    let (headline, raw_body) = if let Some((prefix, after)) = first.split_once(": ")
        && is_label_prefix(prefix)
    {
        (capitalize_first(prefix), join_body(after, rest))
    } else if let Some(prefix) = first.strip_suffix(':')
        && is_label_prefix(prefix)
    {
        (capitalize_first(prefix), rest.trim().to_string())
    } else {
        (capitalize_first(first), rest.trim().to_string())
    };
    let detail = extract_json_message(&raw_body);
    let classify_body = if raw_body.is_empty() { t } else { &raw_body };
    let kind = classify_kind(classify_body, &detail, None, ErrorKind::Other);
    let hint = hint_for(
        kind,
        if detail.is_empty() {
            &headline
        } else {
            &detail
        },
    );
    ErrorSummary {
        headline,
        headline_kind: HeadlineKind::Plain,
        status: None,
        detail,
        kind,
        hint,
    }
}

/// Strip leading `"turn failed:"` and `"request failed:"` prefixes repeatedly.
fn strip_wrapper_chain(mut text: &str) -> &str {
    loop {
        text = text.trim();
        if let Some(rest) = strip_prefix_ci(text, "turn failed:") {
            text = rest;
        } else if let Some(rest) = strip_prefix_ci(text, "request failed:") {
            text = rest;
        } else {
            return text;
        }
    }
}

/// Strip one or more `request failed (NNN):` wrappers (plus any interleaved
/// `request failed:` wrappers), returning the innermost `(code_str, status, body)`.
fn strip_request_failed_status_chain(text: &str) -> Option<(&str, u16, &str)> {
    let mut current = strip_wrapper_chain(text);
    let mut last = None;
    while let Some((code_str, status, body)) = parse_request_failed_status(current) {
        let next = strip_wrapper_chain(body);
        last = Some((code_str, status, next));
        current = next;
    }
    last
}

fn parse_request_failed_status(text: &str) -> Option<(&str, u16, &str)> {
    let rest = strip_prefix_ci(text, "request failed (")?;
    let close = rest.find("):")?;
    let code = &rest[..close];
    if code.is_empty() || !code.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let status = code.parse::<u16>().ok()?;
    Some((code, status, rest[close + 2..].trim()))
}

fn leading_status_code(text: &str) -> Option<u16> {
    let (code, _) = text.split_once(':')?;
    let code = code.trim();
    if code.len() == 3 && code.chars().all(|c| c.is_ascii_digit()) {
        code.parse::<u16>().ok()
    } else {
        None
    }
}

fn classify_kind(raw_body: &str, detail: &str, status: Option<u16>, base: ErrorKind) -> ErrorKind {
    if is_model_unavailable(raw_body, detail, status) {
        return ErrorKind::ModelUnavailable;
    }
    if base == ErrorKind::RegionBlocked
        || pled_harness_types::is_region_block(status, raw_body)
        || pled_harness_types::is_region_block(status, detail)
    {
        return ErrorKind::RegionBlocked;
    }
    if base != ErrorKind::Other {
        return base;
    }
    match status {
        Some(401 | 403) => ErrorKind::Auth,
        Some(429 | 529) => ErrorKind::RateLimit,
        Some(451) => ErrorKind::RegionBlocked,
        _ => ErrorKind::Other,
    }
}

fn hint_for(kind: ErrorKind, detail: &str) -> Option<String> {
    match kind {
        ErrorKind::RegionBlocked if !detail.contains("Settings → Providers") => {
            Some(t!("app-error-region-proxy-hint"))
        }
        ErrorKind::RegionBlocked
        | ErrorKind::ModelUnavailable
        | ErrorKind::Auth
        | ErrorKind::RateLimit
        | ErrorKind::Network
        | ErrorKind::Other => None,
    }
}

fn is_model_unavailable(raw_body: &str, detail: &str, status: Option<u16>) -> bool {
    let raw_lower = raw_body.to_ascii_lowercase();
    let detail_lower = detail.to_ascii_lowercase();
    let has = |needle: &str| raw_lower.contains(needle) || detail_lower.contains(needle);
    if has("isn't included")
        || has("is not included")
        || has("has been deprecated")
        || has("modeldeprecated")
        || has("model is unavailable")
        || has("model not found")
        || has("model_not_found")
    {
        return true;
    }
    status == Some(404) && has("model")
}

/// `text` without `prefix`, ASCII case-insensitive — old sessions and other
/// emitters are not guaranteed to keep the exact casing.
pub fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        // `get` succeeding proves `prefix.len()` is a char boundary.
        Some(&text[prefix.len()..])
    } else {
        None
    }
}

/// A `: ` split is only a label when the left side reads like one: short,
/// single-line, letters and spaces — not a URL or a path fragment.
fn is_label_prefix(prefix: &str) -> bool {
    !prefix.is_empty()
        && prefix.chars().count() <= 48
        && prefix
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '(' | ')'))
        && prefix.chars().any(|c| c.is_alphabetic())
}

/// `rest` after the split prefix plus any lines that followed the first one.
fn join_body(after: &str, rest: &str) -> String {
    let mut body = after.trim().to_string();
    let rest = rest.trim();
    if !rest.is_empty() {
        if !body.is_empty() {
            body.push('\n');
        }
        body.push_str(rest);
    }
    body
}

/// Provider error bodies sometimes carry raw JSON (`{"error":{"message":…}}`)
/// from older sessions or third-party sources; when one does, the message
/// field is the part a human wants. Anything unparseable stays as it was.
pub fn extract_json_message(body: &str) -> String {
    let t = body.trim();
    if !t.starts_with('{') && !t.starts_with('[') {
        return body.to_string();
    }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(t) else {
        return body.to_string();
    };
    v.get("error")
        .and_then(|e| e.get("message"))
        .or_else(|| v.get("message"))
        .and_then(|m| m.as_str())
        .map(str::to_string)
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| body.to_string())
}

/// First char uppercased, the rest untouched (`some error` → `Some error`).
fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
#[path = "error_text_tests.rs"]
mod error_text_tests;
