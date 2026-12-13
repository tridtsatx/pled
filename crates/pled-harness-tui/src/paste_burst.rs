//! Paste detection on Windows, where no bracketed paste arrives.
//!
//! crossterm reads Windows console input records, which have no paste marker:
//! a paste from the terminal (Windows Terminal, Alacritty, conhost) is a run
//! of key events, its line breaks plain `Enter` presses — each of which would
//! submit the prompt. A person does not press a character key and then `Enter`
//! within [`BURST_MS`], a paste delivers them back to back, so such an `Enter`
//! is rewritten to `shift+enter` (the `newline` binding) before the keymap
//! sees it.
//!
//! No timer: the previous text key's arrival time is the only state. Off
//! Windows `app` never calls [`PasteBurst::classify`], and the VT input
//! carries real bracketed pastes.
//!
//! ponytail: a time threshold, not a paste buffer — a large paste inserts char
//! by char (no `[Pasted text]` chip) and a stall longer than [`BURST_MS`]
//! between two pasted keys submits at that line break. Buffer the burst into
//! one `Event::Paste` if either shows up in practice.

use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

#[cfg(test)]
#[path = "paste_burst_tests.rs"]
mod paste_burst_tests;

/// Longest gap between a text key and the `Enter` after it that still reads as
/// one paste. A paste is processed key after key with at most a frame between;
/// the fastest rolling typist leaves a text key and `Enter` more than this apart.
pub const BURST_MS: u128 = 40;

/// Arrival time of the previous text key.
#[derive(Debug, Default)]
pub struct PasteBurst {
    last_text: Option<Instant>,
}

/// A key that makes up pasted text: a character, `Enter` or `Tab`, shifted at most.
fn is_text(key: &KeyEvent) -> bool {
    matches!(key.code, KeyCode::Char(_) | KeyCode::Enter | KeyCode::Tab)
        && key.modifiers.difference(KeyModifiers::SHIFT).is_empty()
}

impl PasteBurst {
    /// The key to hand to the keymap: `key`, or `shift+enter` for an `Enter`
    /// pressed right after another text key. `in_prompt` is false while an
    /// overlay or menu has the keys, where `Enter` always means itself.
    pub fn classify(&mut self, key: KeyEvent, now: Instant, in_prompt: bool) -> KeyEvent {
        // Releases carry no text and must not move the burst's clock.
        if key.kind == KeyEventKind::Release {
            return key;
        }
        if !is_text(&key) {
            self.last_text = None;
            return key;
        }
        let in_burst = self
            .last_text
            .is_some_and(|at| now.saturating_duration_since(at).as_millis() <= BURST_MS);
        self.last_text = Some(now);
        if in_prompt && in_burst && key.code == KeyCode::Enter && key.modifiers.is_empty() {
            return KeyEvent::new_with_kind(KeyCode::Enter, KeyModifiers::SHIFT, key.kind);
        }
        key
    }
}
