//! Paste chips: thresholds, tokens, expansion, whole-chip deletes, caps.

use std::collections::VecDeque;

use super::*;

fn lines(n: usize) -> String {
    (1..=n).map(|i| format!("line {i}\n")).collect()
}

#[test]
fn only_a_large_paste_becomes_a_chip() {
    assert!(!wants_chip("short"));
    assert!(!wants_chip(&lines(CHIP_MIN_LINES - 1)));
    assert!(wants_chip(&lines(CHIP_MIN_LINES)));
    assert!(wants_chip(&"x".repeat(CHIP_MIN_CHARS)));
}

#[test]
fn tokens_name_the_size_and_parse_back() {
    let mut pastes = PastedTexts::default();
    let empty = VecDeque::new();
    let many = pastes.add(lines(120), "", &empty).expect("room");
    let wide = pastes.add("y".repeat(5000), "", &empty).expect("room");
    assert_eq!(many, "[Pasted #1, 120 lines]");
    assert_eq!(wide, "[Pasted #2, 5000 chars]");
    assert_eq!(token_len(&format!("{many} tail")), Some(many.len()));
    assert_eq!(token_len("[Pasted #1, 120 linez]"), None);
    assert_eq!(token_len("[Pasted #, 3 lines]"), None);
}

#[test]
fn expansion_replaces_backed_tokens_only() {
    let mut pastes = PastedTexts::default();
    let label = pastes.add(lines(12), "", &VecDeque::new()).expect("room");
    let prompt = format!("look: {label} and [Pasted #9, 3 lines] end");
    assert_eq!(
        pastes.expand(&prompt),
        format!("look: {} and [Pasted #9, 3 lines] end", lines(12))
    );
}

#[test]
fn backspace_and_delete_take_the_whole_chip() {
    let mut input = InputState::default();
    let label = input
        .pastes
        .add(lines(12), "", &VecDeque::new())
        .expect("room");
    input.insert_str(&format!("a{label}b"));
    input.cursor = 1 + label.chars().count();
    input.backspace();
    assert_eq!(input.text, "ab");
    assert_eq!(input.cursor, 1);

    input.insert_str(&label);
    input.cursor = 1;
    input.delete();
    assert_eq!(input.text, "ab");
    assert_eq!(input.cursor, 1);

    // A plain char still goes one at a time.
    input.backspace();
    assert_eq!(input.text, "b");
}

#[test]
fn a_text_lives_while_the_draft_or_history_names_it() {
    let mut pastes = PastedTexts::default();
    let mut history = VecDeque::new();
    let kept = pastes.add(lines(12), "", &history).expect("room");
    let dropped = pastes.add(lines(13), &kept, &history).expect("room");
    history.push_back(format!("sent {kept}"));
    pastes.prune("", &history);
    assert_eq!(pastes.len(), 1);
    assert_eq!(pastes.expand(&kept), lines(12));
    assert_eq!(pastes.expand(&dropped), dropped);
}

#[test]
fn the_caps_evict_history_first_and_refuse_past_the_draft() {
    let mut pastes = PastedTexts::default();
    let mut history = VecDeque::new();
    let mut live = String::new();
    for i in 0..MAX_PASTES {
        let label = pastes.add(lines(12 + i), &live, &history).expect("room");
        if i == 0 {
            history.push_back(label);
        } else {
            live.push_str(&label);
        }
    }
    assert_eq!(pastes.len(), MAX_PASTES);
    // One more: the history-only text makes room.
    let extra = pastes.add(lines(40), &live, &history).expect("room");
    live.push_str(&extra);
    assert_eq!(pastes.len(), MAX_PASTES);
    assert_eq!(pastes.expand(&history[0]), history[0]);
    // Everything left is the draft's own: no room.
    assert!(pastes.add(lines(41), &live, &history).is_none());
}

#[test]
fn ids_start_above_the_tokens_history_already_names() {
    let mut pastes = PastedTexts::default();
    // Loaded from an earlier run: its text is gone with that process.
    let history = VecDeque::from(["old [Pasted #7, 12 lines]".to_string()]);
    let label = pastes.add(lines(12), "", &history).expect("room");
    assert_eq!(label, "[Pasted #8, 12 lines]");
    assert_eq!(
        pastes.unbacked_token(&history[0]),
        Some("[Pasted #7, 12 lines]")
    );
    assert_eq!(pastes.unbacked_token(&label), None);
}
