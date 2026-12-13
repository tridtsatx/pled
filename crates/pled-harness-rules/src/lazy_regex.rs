//! A regex that is compiled on first use.
//!
//! Built-in rules are parsed once per process but most of them never run (a session
//! writes a handful of languages), and a compiled `regex::Regex` costs tens of KiB.
//! Compiling on first use keeps that cost proportional to the languages actually
//! written. Clones share the cell, so a rule cloned into several rule sets still
//! compiles once.

use std::sync::{Arc, OnceLock};

use regex::{Regex, RegexBuilder};

/// Compiled-program size cap for every rule regex.
const REGEX_SIZE_LIMIT: usize = 1 << 20;

#[derive(Clone, Debug)]
pub struct LazyRegex(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    source: String,
    compiled: OnceLock<Result<Regex, regex::Error>>,
}

/// Compile `pattern` with the rule size cap.
pub(crate) fn compile(pattern: &str) -> Result<Regex, regex::Error> {
    RegexBuilder::new(pattern)
        .size_limit(REGEX_SIZE_LIMIT)
        .build()
}

impl LazyRegex {
    /// Compiled now: a bad pattern is an error the rule loader can report.
    pub fn eager(pattern: &str) -> Result<LazyRegex, regex::Error> {
        let re = compile(pattern)?;
        let compiled = OnceLock::new();
        let _ = compiled.set(Ok(re));
        Ok(LazyRegex(Arc::new(Inner {
            source: pattern.to_string(),
            compiled,
        })))
    }

    /// Compiled on first use. For patterns known to be valid (the embedded rules; a
    /// unit test compiles every one). A pattern that still fails never matches.
    pub fn lazy(pattern: &str) -> LazyRegex {
        LazyRegex(Arc::new(Inner {
            source: pattern.to_string(),
            compiled: OnceLock::new(),
        }))
    }

    pub fn as_str(&self) -> &str {
        &self.0.source
    }

    /// Whether the program has been built yet.
    pub fn is_compiled(&self) -> bool {
        self.0.compiled.get().is_some()
    }

    /// Compile (once) and return the outcome.
    pub fn compiled(&self) -> Result<&Regex, &regex::Error> {
        self.0
            .compiled
            .get_or_init(|| compile(&self.0.source))
            .as_ref()
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.compiled().is_ok_and(|re| re.is_match(text))
    }

    /// Start offsets of every non-overlapping match.
    pub fn match_starts<'a>(&'a self, text: &'a str) -> impl Iterator<Item = usize> + 'a {
        self.compiled()
            .ok()
            .into_iter()
            .flat_map(move |re| re.find_iter(text).map(|m| m.start()))
    }

    /// Both handles share one compiled program.
    pub fn same_program(&self, other: &LazyRegex) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
