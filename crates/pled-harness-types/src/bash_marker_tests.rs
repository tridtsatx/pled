use super::*;

#[test]
fn the_line_round_trips_through_split() {
    let output = format!("partial\nlines\n{}", timed_out_line(30));
    let (timed_out, rest) = split_timed_out(&output);
    assert!(timed_out);
    assert_eq!(rest, "partial\nlines");
}

#[test]
fn the_marker_carries_the_budget_and_says_killed() {
    assert_eq!(timed_out_line(5), "[timed out after 5s, killed]");
}

#[test]
fn output_without_the_marker_is_returned_untouched() {
    let (timed_out, rest) = split_timed_out("ok\n[exit code 1]");
    assert!(!timed_out);
    assert!(matches!(
        rest,
        std::borrow::Cow::Borrowed("ok\n[exit code 1]")
    ));
}

#[test]
fn text_that_merely_mentions_it_is_not_the_marker() {
    let (timed_out, _) = split_timed_out("the build timed out after 3s");
    assert!(!timed_out);
}
