//! Exact-value redaction of known secret strings (API keys, tokens, auth headers).
//! Pure in-memory matching with no IO or logging dependencies.

use std::borrow::Cow;

/// Shorter values are not secrets worth a label, and would hit ordinary text.
pub const MIN_SECRET_BYTES: usize = 8;
/// No credential is longer (a JWT access token is a few KiB).
pub const MAX_SECRET_BYTES: usize = 8 * 1024;
/// Values kept; a daemon holds a few per configured provider and login.
pub const MAX_SECRETS: usize = 128;

struct Secret {
    value: Box<[u8]>,
    label: String,
}

/// An immutable set of known secret values and the labels that replace them.
pub struct SecretSet {
    /// Longest first, so the longest value wins where two start at one byte.
    secrets: Vec<Secret>,
    /// Whether some value starts with this byte: the scan skips the rest.
    first: [bool; 256],
    longest: usize,
}

impl Default for SecretSet {
    fn default() -> Self {
        Self::new(std::iter::empty())
    }
}

// Never prints a value.
impl std::fmt::Debug for SecretSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretSet")
            .field("len", &self.secrets.len())
            .finish()
    }
}

impl SecretSet {
    /// `(what, value)` pairs, `what` naming the secret in its label. Values are
    /// trimmed; short, oversized and repeated ones are dropped, and so is
    /// anything past [`MAX_SECRETS`].
    pub fn new(entries: impl IntoIterator<Item = (String, String)>) -> Self {
        Self::new_with_dropped(entries).0
    }

    /// Like [`Self::new`], also returning the count of oversized/excess values dropped.
    pub fn new_with_dropped(entries: impl IntoIterator<Item = (String, String)>) -> (Self, usize) {
        let mut secrets: Vec<Secret> = Vec::new();
        let mut dropped = 0usize;
        for (what, value) in entries {
            let value = value.trim().as_bytes();
            if value.len() < MIN_SECRET_BYTES || secrets.iter().any(|s| *s.value == *value) {
                continue;
            }
            if value.len() > MAX_SECRET_BYTES || secrets.len() == MAX_SECRETS {
                dropped += 1;
                continue;
            }
            secrets.push(Secret {
                value: value.into(),
                label: format!("[redacted: {what}]"),
            });
        }
        secrets.sort_by_key(|s| std::cmp::Reverse(s.value.len()));
        let mut first = [false; 256];
        for secret in &secrets {
            first[usize::from(secret.value[0])] = true;
        }
        let longest = secrets.first().map_or(0, |s| s.value.len());
        (
            Self {
                secrets,
                first,
                longest,
            },
            dropped,
        )
    }

    pub fn is_empty(&self) -> bool {
        self.secrets.is_empty()
    }

    pub fn len(&self) -> usize {
        self.secrets.len()
    }

    /// The first label of this set that `text` holds: a model quoting one back
    /// is using a value it never saw.
    pub fn label_in(&self, text: &str) -> Option<&str> {
        self.secrets
            .iter()
            .map(|secret| secret.label.as_str())
            .find(|label| text.contains(label))
    }

    fn at(&self, text: &[u8], at: usize) -> Option<&Secret> {
        if !self.first[usize::from(text[at])] {
            return None;
        }
        self.secrets
            .iter()
            .find(|secret| text[at..].starts_with(&secret.value))
    }

    /// `text` with every known value replaced by its label; borrowed when there was none.
    pub fn redact_bytes<'a>(&self, text: &'a [u8]) -> Cow<'a, [u8]> {
        if self.secrets.is_empty() {
            return Cow::Borrowed(text);
        }
        let mut out: Vec<u8> = Vec::new();
        let mut copied = 0;
        let mut at = 0;
        while at < text.len() {
            match self.at(text, at) {
                Some(secret) => {
                    out.extend_from_slice(&text[copied..at]);
                    out.extend_from_slice(secret.label.as_bytes());
                    at += secret.value.len();
                    copied = at;
                }
                None => at += 1,
            }
        }
        if copied == 0 {
            return Cow::Borrowed(text);
        }
        out.extend_from_slice(&text[copied..]);
        Cow::Owned(out)
    }

    /// [`Self::redact_bytes`] on text.
    pub fn redact<'a>(&self, text: &'a str) -> Cow<'a, str> {
        match self.redact_bytes(text.as_bytes()) {
            Cow::Borrowed(_) => Cow::Borrowed(text),
            Cow::Owned(bytes) => Cow::Owned(
                String::from_utf8(bytes)
                    .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned()),
            ),
        }
    }

    /// [`Self::redact`] of a string that is already owned: no copy when no value is in it.
    pub fn redact_owned(&self, text: String) -> String {
        match self.redact(&text) {
            Cow::Borrowed(_) => text,
            Cow::Owned(redacted) => redacted,
        }
    }

    /// Where the tail of `text` that may be the start of a value cut by the end
    /// of a chunk begins; `text.len()` when no tail may be.
    #[doc(hidden)]
    pub fn cut_from(&self, text: &[u8]) -> usize {
        let window = text.len().saturating_sub(self.longest.saturating_sub(1));
        (window..text.len())
            .find(|&at| {
                self.first[usize::from(text[at])]
                    && self
                        .secrets
                        .iter()
                        .any(|secret| secret.value.starts_with(&text[at..]))
            })
            .unwrap_or(text.len())
    }
}
