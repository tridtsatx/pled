//! Exact-value redaction of the secrets the daemon holds — provider API keys,
//! stored logins, MCP auth — out of everything a tool or a process prints:
//! each occurrence of a known value becomes a label such as
//! `[redacted: bubna api key]`.

use std::borrow::Cow;
use std::sync::{Arc, RwLock};

pub use pled_harness_types::redact::{MAX_SECRET_BYTES, MAX_SECRETS, MIN_SECRET_BYTES, SecretSet};

/// The daemon-wide, replaceable [`SecretSet`]. Clones share one set.
#[derive(Clone, Default)]
pub struct Redactor {
    set: Arc<RwLock<Arc<SecretSet>>>,
}

impl std::fmt::Debug for Redactor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Redactor").field(&self.current()).finish()
    }
}

impl Redactor {
    /// Replace the set; what is read from now on is redacted with it.
    pub fn set(&self, secrets: SecretSet) {
        *self.set.write().unwrap_or_else(|p| p.into_inner()) = Arc::new(secrets);
    }

    pub fn current(&self) -> Arc<SecretSet> {
        self.set.read().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

/// Redaction of one output stream read in arbitrary chunks: a value split
/// between two chunks is caught by holding back the tail that may begin it
/// (less than one value) until the next chunk, or [`Self::finish`].
#[derive(Debug, Default)]
pub struct StreamRedactor {
    held: Vec<u8>,
}

impl StreamRedactor {
    /// What of `held + chunk` is safe to pass on now, redacted.
    pub fn push<'a>(&mut self, secrets: &SecretSet, chunk: &'a [u8]) -> Cow<'a, [u8]> {
        if self.held.is_empty() && secrets.is_empty() {
            return Cow::Borrowed(chunk);
        }
        self.held.extend_from_slice(chunk);
        let mut text = secrets.redact_bytes(&self.held).into_owned();
        self.held = text.split_off(secrets.cut_from(&text));
        Cow::Owned(text)
    }

    /// The held tail once the stream ended: no value follows it any more.
    pub fn finish(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.held)
    }
}

#[cfg(test)]
#[path = "redact_tests.rs"]
mod redact_tests;
