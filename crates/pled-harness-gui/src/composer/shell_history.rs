//! Input history for the composer: Up/Down recall with the draft kept aside, shared
//! in-memory with `pled_harness_app::bash::record_history` (same cap and dedupe as the TUI) and
//! seeded from the shared `history.jsonl`. One instance holds the shell commands (`!cmd`
//! lines, shown with their `!`), another the prompts (every other line).

use std::collections::VecDeque;

use pled_harness_app::bash::record_history;

#[cfg(test)]
#[path = "shell_history_tests.rs"]
mod shell_history_tests;

/// Bounded history plus the browse cursor. In shell mode (the default) entries hold the
/// command without `!`; in prompt mode they are the prompts as sent.
#[derive(Debug)]
pub struct InputHistory {
    /// The prefix a recalled entry is shown with: `!` for commands, nothing for prompts.
    prefix: &'static str,
    entries: VecDeque<String>,
    /// Index of the entry on display while the user browses with Up/Down.
    browsing: Option<usize>,
    /// The draft (full text, `!` included) shown before the first Up.
    draft: String,
}

impl Default for InputHistory {
    /// The shell-command history.
    fn default() -> Self {
        Self::with_prefix("!")
    }
}

impl InputHistory {
    fn with_prefix(prefix: &'static str) -> Self {
        Self {
            prefix,
            entries: VecDeque::new(),
            browsing: None,
            draft: String::new(),
        }
    }

    /// The prompt history (everything that is not a `!` line).
    pub fn prompts() -> Self {
        Self::with_prefix("")
    }

    /// Whether Up/Down is currently walking the history.
    pub fn is_browsing(&self) -> bool {
        self.browsing.is_some()
    }

    /// The text of a persisted line that belongs to this history, without its prefix.
    fn own<'a>(&self, text: &'a str) -> Option<&'a str> {
        match self.prefix {
            "" => (!text.starts_with('!')).then_some(text),
            prefix => text.strip_prefix(prefix),
        }
    }

    /// Records a submitted command (distinct: a repeat moves to the newest slot).
    pub fn record(&mut self, cmd: &str) {
        record_history(&mut self.entries, cmd);
        self.stop_browsing();
    }

    /// Puts persisted history (`history.jsonl` texts, oldest first) behind what this run
    /// already recorded; only this history's lines count (`!cmd` lines, or all the others).
    pub fn seed(&mut self, loaded: Vec<String>) {
        let typed = std::mem::take(&mut self.entries);
        for text in &loaded {
            if let Some(cmd) = self.own(text) {
                record_history(&mut self.entries, cmd);
            }
        }
        for cmd in &typed {
            record_history(&mut self.entries, cmd);
        }
        self.stop_browsing();
    }

    /// Up: the next older command as full draft text (`!cmd`), `None` at the oldest or when
    /// there is no history. `current` is the draft on display, kept for the way back down.
    pub fn prev(&mut self, current: &str) -> Option<String> {
        let idx = match self.browsing {
            None => {
                let last = self.entries.len().checked_sub(1)?;
                self.draft = current.to_owned();
                last
            }
            Some(0) => return None,
            Some(idx) => idx - 1,
        };
        self.browsing = Some(idx);
        Some(format!("{}{}", self.prefix, self.entries[idx]))
    }

    /// Down: the next newer command, or the saved draft after the newest one. `None` when
    /// not browsing.
    pub fn next(&mut self) -> Option<String> {
        let idx = self.browsing?;
        if idx + 1 < self.entries.len() {
            self.browsing = Some(idx + 1);
            Some(format!("{}{}", self.prefix, self.entries[idx + 1]))
        } else {
            self.browsing = None;
            Some(std::mem::take(&mut self.draft))
        }
    }

    /// Ends browsing when `current` is no longer the entry on display (the user edited it, or
    /// something replaced the draft), so Down never throws their text away.
    pub fn sync(&mut self, current: &str) {
        let shown = self
            .browsing
            .and_then(|idx| self.entries.get(idx))
            .map(String::as_str);
        if self.browsing.is_some() && current.strip_prefix(self.prefix) != shown {
            self.stop_browsing();
        }
    }

    /// Leaves browsing with whatever is on display as the user's own text.
    pub fn stop_browsing(&mut self) {
        self.browsing = None;
        self.draft.clear();
    }

    #[cfg(test)]
    pub(super) fn entries(&self) -> Vec<&str> {
        self.entries.iter().map(String::as_str).collect()
    }
}

/// `true` when the caret sits on the first logical line (no newline before it).
pub fn caret_on_first_line(text: &str, caret: usize) -> bool {
    !text.get(..caret).unwrap_or(text).contains('\n')
}

/// `true` when the caret sits on the last logical line (no newline after it).
pub fn caret_on_last_line(text: &str, caret: usize) -> bool {
    !text.get(caret..).unwrap_or("").contains('\n')
}
