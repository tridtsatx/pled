//! Large text pastes as chips. A paste of [`CHIP_MIN_LINES`] lines or
//! [`CHIP_MIN_CHARS`] chars goes into the prompt as one token,
//! `[Pasted #1, 120 lines]`, and its text waits here; submitting expands every
//! token back into its text (the expanded prompt is bounded by
//! `PROMPT_MAX_BYTES`, see `AppState::take_prompt`). Backspace or Delete next to
//! a token removes it whole, and a token no longer in the prompt (nor in its
//! history) drops its text. Only the in-memory history holds tokens: the
//! history file gets the expanded text (`InputState::persist_expanded`), so a
//! token never outlives the process that holds its text.
//!
//! Cap: [`MAX_PASTES`] texts, [`MAX_PASTE_BYTES`] bytes in all. Owner: the
//! session's `InputState` (it moves with the draft on a session switch).
//! Invalidation: [`PastedTexts::prune`] on every paste and every submit keeps
//! only the texts the prompt or its history still names; past the caps the
//! oldest ones the prompt itself does not name go first.

use std::collections::VecDeque;

use std::time::Instant;

use pled_harness_i18n::t;
use pled_harness_types::{PROMPT_MAX_BYTES, ToastLevel};

use super::ClientState;
use super::input::{InputState, char_to_byte_index};
use super::transcript::TranscriptRender;

#[cfg(test)]
#[path = "pasted_text_tests.rs"]
mod pasted_text_tests;

/// A paste with at least this many lines becomes a chip.
pub const CHIP_MIN_LINES: usize = 10;
/// A paste with at least this many chars becomes a chip.
pub const CHIP_MIN_CHARS: usize = 1_000;
/// Texts kept at once (the prompt's and its history's together).
pub const MAX_PASTES: usize = 16;
/// Bytes kept at once: one full prompt's worth for the draft, one for history.
pub const MAX_PASTE_BYTES: usize = 2 * PROMPT_MAX_BYTES;

const TOKEN_HEAD: &str = "[Pasted #";

/// `text` cut to at most `cap` bytes, on a char boundary; whether it was cut.
pub fn cut_at_bytes(mut text: String, cap: usize) -> (String, bool) {
    if text.len() <= cap {
        return (text, false);
    }
    let mut end = cap;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    (text, true)
}

/// Whether `text` is large enough to paste as a chip.
pub fn wants_chip(text: &str) -> bool {
    text.lines().nth(CHIP_MIN_LINES - 1).is_some() || text.chars().nth(CHIP_MIN_CHARS - 1).is_some()
}

/// Byte length of the chip token `s` starts with (`[Pasted #<n>, <m> lines]`
/// or `... chars]`), whether or not a text backs it.
pub fn token_len(s: &str) -> Option<usize> {
    let rest = s.strip_prefix(TOKEN_HEAD)?;
    let digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let id = digits(rest);
    let rest = rest.get(id..)?.strip_prefix(", ").filter(|_| id > 0)?;
    let count = digits(rest);
    let tail = rest.get(count..)?;
    let unit = [" lines]", " chars]"]
        .into_iter()
        .find(|unit| tail.starts_with(unit))
        .filter(|_| count > 0)?;
    Some(s.len() - tail.len() + unit.len())
}

#[derive(Clone, Debug)]
struct PastedText {
    /// The token in the prompt, e.g. `[Pasted #3, 120 lines]`.
    label: String,
    text: String,
}

/// The texts behind the chips of one draft (and its history).
#[derive(Clone, Debug, Default)]
pub struct PastedTexts {
    records: Vec<PastedText>,
    /// Monotonic, never reused, and above every id the draft or history
    /// already names: an old token never expands to a newer paste.
    counter: usize,
}

impl PastedTexts {
    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    fn total_bytes(&self) -> usize {
        self.records.iter().map(|r| r.text.len()).sum()
    }

    /// Keep `text` and return the token for it, or `None` when the texts the
    /// draft `live` still names leave no room for it.
    pub fn add(&mut self, text: String, live: &str, history: &VecDeque<String>) -> Option<String> {
        self.prune(live, history);
        // Make room: oldest first, never a text the draft itself names.
        while self.records.len() >= MAX_PASTES || self.total_bytes() + text.len() > MAX_PASTE_BYTES
        {
            let victim = self
                .records
                .iter()
                .position(|r| !live.contains(r.label.as_str()))?;
            self.records.remove(victim);
        }
        self.counter = self
            .counter
            .max(max_token_id(live))
            .max(history.iter().map(|h| max_token_id(h)).max().unwrap_or(0))
            + 1;
        let lines = text.lines().count();
        let label = if lines > 1 {
            format!("{TOKEN_HEAD}{}, {lines} lines]", self.counter)
        } else {
            format!(
                "{TOKEN_HEAD}{}, {} chars]",
                self.counter,
                text.chars().count()
            )
        };
        self.records.push(PastedText {
            label: label.clone(),
            text,
        });
        Some(label)
    }

    /// Drop the texts neither the draft nor its history names any more.
    pub fn prune(&mut self, live: &str, history: &VecDeque<String>) {
        self.records.retain(|r| {
            live.contains(r.label.as_str()) || history.iter().any(|h| h.contains(r.label.as_str()))
        });
    }

    /// `text` with every token that has a text replaced by it; anything else
    /// (a token typed by hand, one whose text was dropped) stays as written.
    pub fn expand(&self, text: &str) -> String {
        if self.records.is_empty() {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find(TOKEN_HEAD) {
            out.push_str(&rest[..at]);
            rest = &rest[at..];
            match self.record_at(rest) {
                Some(record) => {
                    out.push_str(&record.text);
                    rest = &rest[record.label.len()..];
                }
                None => {
                    out.push_str(TOKEN_HEAD);
                    rest = &rest[TOKEN_HEAD.len()..];
                }
            }
        }
        out.push_str(rest);
        out
    }

    /// The first token in `text` that no text backs any more (its paste was
    /// dropped, then the token came back by undo or by hand).
    pub fn unbacked_token<'t>(&self, text: &'t str) -> Option<&'t str> {
        let mut rest = text;
        while let Some(at) = rest.find(TOKEN_HEAD) {
            rest = &rest[at..];
            match token_len(rest) {
                Some(len) if self.record_at(rest).is_none() => return Some(&rest[..len]),
                Some(len) => rest = &rest[len..],
                None => rest = &rest[TOKEN_HEAD.len()..],
            }
        }
        None
    }

    /// The record whose token `s` starts with.
    fn record_at(&self, s: &str) -> Option<&PastedText> {
        let len = token_len(s)?;
        self.records.iter().find(|r| r.label == s[..len])
    }

    /// Byte range of a backed token ending exactly at `end`.
    fn token_ending_at(&self, text: &str, end: usize) -> Option<std::ops::Range<usize>> {
        let before = text.get(..end)?;
        self.records
            .iter()
            .find(|r| before.ends_with(r.label.as_str()))
            .map(|r| end - r.label.len()..end)
    }

    /// Byte range of a backed token starting exactly at `start`.
    fn token_starting_at(&self, text: &str, start: usize) -> Option<std::ops::Range<usize>> {
        let after = text.get(start..)?;
        self.records
            .iter()
            .find(|r| after.starts_with(r.label.as_str()))
            .map(|r| start..start + r.label.len())
    }
}

/// The largest paste id among the tokens in `text`, 0 when there is none.
fn max_token_id(text: &str) -> usize {
    let mut max = 0;
    let mut rest = text;
    while let Some(at) = rest.find(TOKEN_HEAD) {
        rest = &rest[at + TOKEN_HEAD.len()..];
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if let Ok(id) = rest[..digits].parse::<usize>() {
            max = max.max(id);
        }
    }
    max
}

impl InputState {
    /// `take` queued `taken` (with its tokens) for the history file: queue
    /// `expanded` instead, so the file never holds a token whose text dies
    /// with this process. The file's own filter keeps a large paste out.
    pub(crate) fn persist_expanded(&mut self, taken: &str, expanded: String) {
        if taken == expanded {
            return;
        }
        if let Some(last) = self.pending_history.last_mut()
            && *last == taken
        {
            *last = expanded;
        }
    }

    /// Backspace right after a chip: the whole chip goes, and its text with
    /// it on the next prune. `false` when no chip ends at the cursor.
    pub(crate) fn backspace_chip(&mut self) -> bool {
        let end = char_to_byte_index(&self.text, self.cursor);
        let Some(range) = self.pastes.token_ending_at(&self.text, end) else {
            return false;
        };
        self.cursor -= self.text[range.clone()].chars().count();
        self.text.replace_range(range, "");
        self.after_chip_edit();
        true
    }

    /// Delete right before a chip: the whole chip goes.
    pub(crate) fn delete_chip(&mut self) -> bool {
        let start = char_to_byte_index(&self.text, self.cursor);
        let Some(range) = self.pastes.token_starting_at(&self.text, start) else {
            return false;
        };
        self.text.replace_range(range, "");
        self.after_chip_edit();
        true
    }

    fn after_chip_edit(&mut self) {
        self.vert_goal = None;
        self.at_closed = false;
        self.bash_complete_closed = false;
    }
}

impl<T: TranscriptRender, D> ClientState<T, D> {
    /// Take the prompt for submission with every paste chip expanded, or `None`
    /// (with a toast, the draft kept) when the expanded text would exceed what a
    /// message may carry, or when a token has lost its text. The in-memory
    /// history keeps the chips; the history file gets the expansion.
    pub fn take_prompt(&mut self, now: Instant) -> Option<String> {
        if let Some(token) = self
            .input
            .pastes
            .unbacked_token(&self.input.text)
            .map(str::to_string)
        {
            self.push_toast(
                ToastLevel::Warn,
                t!("app-paste-gone-title"),
                Some(t!("app-paste-gone-detail", token = token)),
                now,
            );
            return None;
        }
        let text = self.input.pastes.expand(&self.input.text);
        if text.len() > PROMPT_MAX_BYTES {
            self.push_toast(
                ToastLevel::Warn,
                t!("app-paste-too-large-title"),
                Some(t!(
                    "app-paste-too-large-detail",
                    bytes = text.len(),
                    limit = PROMPT_MAX_BYTES
                )),
                now,
            );
            return None;
        }
        let taken = self.input.take();
        let input = &mut self.session.input;
        input.persist_expanded(&taken, text.clone());
        input.pastes.prune(&input.text, &input.history);
        Some(text)
    }
}
