use pled_harness_types::{ContentBlock, Role};

use super::*;

fn text_of(m: &Message) -> &str {
    match &m.content[0] {
        ContentBlock::Text { text } => text,
        other => panic!("not text: {other:?}"),
    }
}

#[test]
fn the_same_seed_gives_the_same_text_and_another_seed_another() {
    let a = words(&mut Rng::new(1), 400);
    assert_eq!(a, words(&mut Rng::new(1), 400));
    assert_ne!(a, words(&mut Rng::new(2), 400));
    assert!(a.len() >= 400 && a.len() < 420);
}

fn dialog(pairs: usize) -> Dialog {
    let mut rng = Rng::new(7);
    let mut d = Dialog::new("n1", &mut rng, 200);
    for _ in 0..pairs {
        d.extend(&mut rng, 80, 200);
    }
    d
}

#[test]
fn a_request_alternates_and_ends_with_the_tail() {
    let d = dialog(3);
    let msgs = d.all();
    assert_eq!(msgs.len(), 7);
    assert_eq!(msgs[0].role, Role::User);
    assert_eq!(msgs[1].role, Role::Assistant);
    assert_eq!(text_of(&msgs[6]), d.tail);
    let prefix = d.prefix(2, "?");
    assert_eq!(prefix.len(), 5);
    assert_eq!(text_of(&prefix[4]), "?");
}

#[test]
fn extending_keeps_the_previous_request_a_strict_prefix() {
    let mut rng = Rng::new(3);
    let mut d = dialog(2);
    let before = d.all();
    d.extend(&mut rng, 80, 200);
    let after = d.all();
    assert_eq!(after.len(), before.len() + 2);
    for (a, b) in before.iter().zip(&after) {
        assert_eq!(a.role, b.role);
        assert_eq!(text_of(a), text_of(b));
    }
}

#[test]
fn a_char_edit_changes_exactly_one_character_after_the_label() {
    let d = dialog(4);
    let e = d.with_char_edit(2);
    let (a, b) = (&d.pairs[2].0, &e.pairs[2].0);
    assert_eq!(a.len(), b.len());
    let diffs: Vec<usize> = a
        .bytes()
        .zip(b.bytes())
        .enumerate()
        .filter(|(_, (x, y))| x != y)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(diffs.len(), 1);
    assert!(diffs[0] >= 3, "after the Q<n>: label");
    assert_eq!(d.pairs[1], e.pairs[1]);
    assert_eq!(d.pairs[3], e.pairs[3]);
    assert_ne!(d.pairs[2].1, d.with_reply_edit(2).pairs[2].1);
}

#[test]
fn deleting_a_pair_keeps_the_prefix_and_shifts_the_rest() {
    let d = dialog(5);
    let cut = d.without_pair(1);
    assert_eq!(cut.turns(), 4);
    assert_eq!(cut.pairs[0], d.pairs[0]);
    assert_eq!(cut.pairs[1], d.pairs[2]);
}

#[test]
fn dialogs_with_different_nonces_share_no_prefix() {
    let (mut a, mut b) = (Rng::new(1), Rng::new(1));
    assert_ne!(Dialog::new("a", &mut a, 10).system, Dialog::new("b", &mut b, 10).system);
}
