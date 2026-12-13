//! Phrase of the day shown on the right of the header (spec §9 extension).
//!
//! The list is static and lives in the binary; the phrase is picked from the day
//! index so it is stable for a whole day and needs no state, timer or storage.

use pled_harness_i18n::key;

#[cfg(test)]
#[path = "phrases_tests.rs"]
mod phrases_tests;

/// Static phrase pool. Keep entries short: they share the header row with the title.
const PHRASES: &[&str] = &[
    "eat the dots, dodge the ghosts",
    "waka waka, ship it",
    "one more turn and it compiles",
    "the ghosts are just tests you skipped",
    "power pellet: cargo clippy",
    "no unwrap survives contact with prod",
    "a warning today is a panic tomorrow",
    "small diffs, big sleep",
    "measure first, then optimise",
    "the maze always has an exit",
    "borrow, don't clone",
    "idle means idle: no timers",
    "read the error, it is telling you",
    "fast is a feature",
    "delete more than you add",
    "every cache needs an owner",
    "green tests, quiet mind",
    "the bug is in the last place you looked",
    "name it well and it explains itself",
    "ship the boring version first",
    "context is expensive, spend it wisely",
    "a hack today is ten patches tomorrow",
    "the terminal is the best UI",
    "keep the maze tidy",
];

/// Fluent message keys corresponding to [`PHRASES`].
const PHRASE_KEYS: &[&str] = &[
    key!("tui-phrase-0"),
    key!("tui-phrase-1"),
    key!("tui-phrase-2"),
    key!("tui-phrase-3"),
    key!("tui-phrase-4"),
    key!("tui-phrase-5"),
    key!("tui-phrase-6"),
    key!("tui-phrase-7"),
    key!("tui-phrase-8"),
    key!("tui-phrase-9"),
    key!("tui-phrase-10"),
    key!("tui-phrase-11"),
    key!("tui-phrase-12"),
    key!("tui-phrase-13"),
    key!("tui-phrase-14"),
    key!("tui-phrase-15"),
    key!("tui-phrase-16"),
    key!("tui-phrase-17"),
    key!("tui-phrase-18"),
    key!("tui-phrase-19"),
    key!("tui-phrase-20"),
    key!("tui-phrase-21"),
    key!("tui-phrase-22"),
    key!("tui-phrase-23"),
];

/// Phrase for `day` (days since the Unix epoch). Deterministic and total.
pub fn phrase_of_the_day(day: u64) -> &'static str {
    let idx = (day % PHRASES.len() as u64) as usize;
    PHRASES[idx]
}

/// Translated phrase for `day` (days since the Unix epoch) in the active language.
pub fn translated_phrase_of_the_day(day: u64) -> String {
    let idx = (day % PHRASE_KEYS.len() as u64) as usize;
    pled_harness_i18n::tr(PHRASE_KEYS[idx])
}

pub use crate::state::transcript::day_index;
