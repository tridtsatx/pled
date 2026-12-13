use std::time::{Duration, Instant};

use super::*;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn enter() -> KeyEvent {
    key(KeyCode::Enter)
}

fn shift_enter() -> KeyEvent {
    KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)
}

fn ms(base: Instant, n: u64) -> Instant {
    base + Duration::from_millis(n)
}

#[test]
fn enter_right_after_a_character_is_a_newline() {
    let t0 = Instant::now();
    let mut burst = PasteBurst::default();
    assert_eq!(
        burst.classify(key(KeyCode::Char('a')), t0, true),
        key(KeyCode::Char('a'))
    );
    assert_eq!(burst.classify(enter(), ms(t0, 1), true), shift_enter());
}

#[test]
fn a_pasted_blank_line_stays_a_newline() {
    let t0 = Instant::now();
    let mut burst = PasteBurst::default();
    burst.classify(key(KeyCode::Char('a')), t0, true);
    assert_eq!(burst.classify(enter(), ms(t0, 1), true), shift_enter());
    assert_eq!(burst.classify(enter(), ms(t0, 2), true), shift_enter());
}

#[test]
fn a_typed_enter_submits() {
    let t0 = Instant::now();
    let mut burst = PasteBurst::default();
    burst.classify(key(KeyCode::Char('a')), t0, true);
    assert_eq!(burst.classify(enter(), ms(t0, 120), true), enter());
}

#[test]
fn a_lone_enter_submits() {
    let mut burst = PasteBurst::default();
    assert_eq!(burst.classify(enter(), Instant::now(), true), enter());
}

#[test]
fn another_key_breaks_the_burst() {
    let t0 = Instant::now();
    let mut burst = PasteBurst::default();
    burst.classify(key(KeyCode::Char('a')), t0, true);
    burst.classify(key(KeyCode::Left), ms(t0, 1), true);
    assert_eq!(burst.classify(enter(), ms(t0, 2), true), enter());
}

#[test]
fn a_chord_is_not_text() {
    let t0 = Instant::now();
    let mut burst = PasteBurst::default();
    let ctrl_s = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
    assert_eq!(burst.classify(ctrl_s, t0, true), ctrl_s);
    assert_eq!(burst.classify(enter(), ms(t0, 1), true), enter());
}

#[test]
fn a_release_neither_converts_nor_moves_the_clock() {
    let t0 = Instant::now();
    let mut burst = PasteBurst::default();
    burst.classify(key(KeyCode::Char('a')), t0, true);
    let release =
        KeyEvent::new_with_kind(KeyCode::Enter, KeyModifiers::NONE, KeyEventKind::Release);
    assert_eq!(burst.classify(release, ms(t0, 30), true), release);
    // 50 ms after the char: past the window, and the release did not extend it.
    assert_eq!(burst.classify(enter(), ms(t0, 50), true), enter());
}

#[test]
fn an_overlay_keeps_enter_as_enter() {
    let t0 = Instant::now();
    let mut burst = PasteBurst::default();
    burst.classify(key(KeyCode::Char('a')), t0, false);
    assert_eq!(burst.classify(enter(), ms(t0, 1), false), enter());
}
