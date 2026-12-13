use super::*;
use crate::economy::handles::handle_of;

#[test]
fn the_line_matches_the_spec_format() {
    let counter = Counter {
        handle: 17,
        context: 84_000,
        window: 1_000_000,
        hit_pct: Some(96),
        cost_usd: Some(1.42),
        pending: Some(PendingCut {
            handle: 9,
            rewrite: 31_000,
            pays_after: Some(9),
        }),
    };
    let text = line(&counter);
    assert_eq!(
        text,
        "[pled #c17] ctx 84K/1M · cache 96% · $1.42 · cut@c09: 31K rewrite, pays off after ~9 calls"
    );
    assert_eq!(handle_of(&format!("result\n{text}")), Some(17));
}

#[test]
fn fields_without_data_are_left_out_and_the_line_is_capped() {
    let counter = Counter {
        handle: 3,
        context: 900,
        window: 1_500_000,
        hit_pct: None,
        cost_usd: None,
        pending: None,
    };
    assert_eq!(line(&counter), "[pled #c3] ctx 900/1.5M");
    let long = Counter {
        handle: u32::MAX,
        context: u32::MAX,
        window: u32::MAX,
        hit_pct: Some(100),
        cost_usd: Some(1e12),
        pending: Some(PendingCut {
            handle: u32::MAX,
            rewrite: u32::MAX,
            pays_after: None,
        }),
    };
    assert!(line(&long).chars().count() <= MAX_LINE_CHARS);
    assert_eq!(tag(5), "[pled #c5]");
}
