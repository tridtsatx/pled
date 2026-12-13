//! One regex type over two engines: the Rust `regex` crate (linear time) and `fancy-regex`
//! (back-tracking, needed only for back-references). Shared by `grep`, `sed` and `expr`.
//!
//! A pattern is translated from POSIX syntax ([`crate::regex_posix`]); when it has a
//! back-reference it is compiled with `fancy-regex`, whose back-track limit keeps a
//! pathological pattern from running forever (the run fails with an error instead).

use crate::UtilError;
use crate::regex_posix::translate;

/// Pattern dialect.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Syntax {
    Basic,
    Extended,
    Fixed,
}

/// Where a match has to sit.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Anchor {
    None,
    /// Begin at the start of the text (`expr STRING : REGEX`).
    Start,
    /// Cover the whole text (`grep -x`).
    Line,
}

/// How to read and compile a pattern.
#[derive(Clone, Copy)]
pub(crate) struct Flavor {
    pub syntax: Syntax,
    pub ignore_case: bool,
    /// GNU sed reads `\n` and `\t` inside brackets.
    pub sed: bool,
    pub anchor: Anchor,
}

impl Flavor {
    pub(crate) fn new(syntax: Syntax) -> Self {
        Self {
            syntax,
            ignore_case: false,
            sed: false,
            anchor: Anchor::None,
        }
    }

    pub(crate) fn ignore_case(mut self, yes: bool) -> Self {
        self.ignore_case = yes;
        self
    }

    pub(crate) fn sed(mut self) -> Self {
        self.sed = true;
        self
    }

    pub(crate) fn anchored(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }
}

/// Capture spans `(start, end)` by group number; group 0 is the whole match.
pub(crate) type Caps = Vec<Option<(usize, usize)>>;

enum Engine {
    Plain(regex::Regex),
    Backtracking(fancy_regex::Regex),
}

pub(crate) struct Re {
    engine: Engine,
}

fn runtime_error(e: &fancy_regex::Error) -> UtilError {
    UtilError::failed(format!("regular expression failed: {e}"))
}

impl Re {
    pub(crate) fn new(pattern: &str, flavor: Flavor) -> Result<Self, UtilError> {
        let (mut source, backrefs) = match flavor.syntax {
            Syntax::Fixed => (regex::escape(pattern), false),
            Syntax::Basic | Syntax::Extended => {
                let t = translate(pattern, flavor.syntax == Syntax::Extended, flavor.sed);
                (t.source, t.backrefs)
            }
        };
        source = match flavor.anchor {
            Anchor::None => source,
            Anchor::Start => format!("^(?:{source})"),
            Anchor::Line => format!("^(?:{source})$"),
        };
        if flavor.ignore_case {
            source.insert_str(0, "(?i)");
        }
        let bad = |e: &dyn std::fmt::Display| {
            UtilError::usage(format!("invalid regular expression '{pattern}': {e}"))
        };
        let engine = if backrefs {
            Engine::Backtracking(
                fancy_regex::RegexBuilder::new(&source)
                    .build()
                    .map_err(|e| bad(&e))?,
            )
        } else {
            Engine::Plain(regex::Regex::new(&source).map_err(|e| bad(&e))?)
        };
        Ok(Self { engine })
    }

    pub(crate) fn is_match(&self, text: &str) -> Result<bool, UtilError> {
        match &self.engine {
            Engine::Plain(re) => Ok(re.is_match(text)),
            Engine::Backtracking(re) => re.is_match(text).map_err(|e| runtime_error(&e)),
        }
    }

    /// The leftmost match starting at or after byte `pos`.
    pub(crate) fn find_at(
        &self,
        text: &str,
        pos: usize,
    ) -> Result<Option<(usize, usize)>, UtilError> {
        match &self.engine {
            Engine::Plain(re) => Ok(re.find_at(text, pos).map(|m| (m.start(), m.end()))),
            Engine::Backtracking(re) => re
                .find_from_pos(text, pos)
                .map(|m| m.map(|m| (m.start(), m.end())))
                .map_err(|e| runtime_error(&e)),
        }
    }

    /// Like [`Re::find_at`], with every group's span.
    pub(crate) fn captures_at(&self, text: &str, pos: usize) -> Result<Option<Caps>, UtilError> {
        match &self.engine {
            Engine::Plain(re) => Ok(re.captures_at(text, pos).map(|c| {
                (0..c.len())
                    .map(|i| c.get(i).map(|m| (m.start(), m.end())))
                    .collect()
            })),
            Engine::Backtracking(re) => re
                .captures_from_pos(text, pos)
                .map(|c| {
                    c.map(|c| {
                        (0..c.len())
                            .map(|i| c.get(i).map(|m| (m.start(), m.end())))
                            .collect()
                    })
                })
                .map_err(|e| runtime_error(&e)),
        }
    }

    /// Number of groups, counting group 0.
    pub(crate) fn group_count(&self) -> usize {
        match &self.engine {
            Engine::Plain(re) => re.captures_len(),
            Engine::Backtracking(re) => re.captures_len(),
        }
    }
}

/// Byte offset of the character boundary after `pos` (or `text.len()`).
pub(crate) fn next_boundary(text: &str, pos: usize) -> usize {
    match text[pos..].chars().next() {
        Some(c) => pos + c.len_utf8(),
        None => text.len() + 1,
    }
}
