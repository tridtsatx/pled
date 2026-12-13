//! Shell-mode Tab completion decisions (no GPUI types): which token the caret is in, what the
//! first Tab inserts (single match / common prefix / first match) and the cycle repeated Tabs
//! walk. The directory read itself is `pled_harness_app::bash::complete::complete_filesystem`, run
//! off the UI thread by the composer.

use pled_harness_app::bash::complete::MAX_COMPLETIONS;

#[cfg(test)]
#[path = "shell_complete_tests.rs"]
mod shell_complete_tests;

/// The whitespace-delimited word ending at `caret` in the draft `text` (which starts with
/// the `!`), as `(byte start, word)`. `None` when the caret is not inside the command.
pub fn token_before_caret(text: &str, caret: usize) -> Option<(usize, &str)> {
    let head = text.get(..caret)?;
    let start = head
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8())
        .max(1);
    head.get(start..).map(|word| (start, word))
}

/// Replacement texts still to be tried by repeated Tab presses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cycle {
    candidates: Vec<String>,
    next: usize,
}

impl Cycle {
    /// The next candidate, wrapping around.
    pub fn step(&mut self) -> &str {
        let idx = self.next % self.candidates.len();
        self.next = (idx + 1) % self.candidates.len();
        &self.candidates[idx]
    }
}

/// What the first Tab does: the text replacing the token and, when several candidates exist,
/// the cycle for the following Tabs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub text: String,
    pub cycle: Option<Cycle>,
}

/// Plans the first Tab for `token` given the directory's matching `replacements`.
///
/// One match: insert it. Several: extend the token to their common prefix when that adds
/// text, otherwise insert the first and let further Tabs cycle. A listing at
/// [`MAX_COMPLETIONS`] may be cut short, so its common prefix proves nothing and is
/// skipped (the cycle then walks the first matches only).
pub fn first_tab(token: &str, replacements: Vec<String>) -> Option<Plan> {
    let truncated = replacements.len() >= MAX_COMPLETIONS;
    let first = replacements.first()?.clone();
    if replacements.len() == 1 {
        return Some(Plan {
            text: first,
            cycle: None,
        });
    }
    if !truncated {
        let prefix = common_prefix(&replacements);
        if prefix.chars().count() > token.chars().count() && prefix.starts_with(token) {
            return Some(Plan {
                text: prefix,
                cycle: Some(Cycle {
                    candidates: replacements,
                    next: 0,
                }),
            });
        }
    }
    Some(Plan {
        text: first,
        cycle: Some(Cycle {
            candidates: replacements,
            next: 1,
        }),
    })
}

/// The longest common prefix of `items`, by characters.
pub fn common_prefix(items: &[String]) -> String {
    let Some(first) = items.first() else {
        return String::new();
    };
    let mut len = first.len();
    for item in &items[1..] {
        len = first[..len]
            .char_indices()
            .zip(item.chars())
            .take_while(|((_, a), b)| a == b)
            .last()
            .map_or(0, |((i, a), _)| i + a.len_utf8());
    }
    first[..len].to_owned()
}

/// A cycle armed after a Tab: valid only while the draft is exactly as the Tab left it.
#[derive(Clone, Debug)]
pub struct ArmedCycle {
    pub cycle: Cycle,
    /// Byte offset where the completed word starts.
    pub start: usize,
    /// The draft right after the insertion, and the caret (end of the word) in it.
    pub text: String,
    pub caret: usize,
}

impl ArmedCycle {
    /// Whether the draft and caret are untouched since the Tab that armed this cycle.
    pub fn matches(&self, text: &str, caret: usize) -> bool {
        self.caret == caret && self.text == text
    }
}
