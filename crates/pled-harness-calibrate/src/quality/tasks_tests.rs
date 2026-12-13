use super::*;

#[test]
fn a_task_is_repeatable_and_its_answer_is_in_the_records() {
    for kind in [Kind::Needle, Kind::MultiHop] {
        let a = build(kind, 3, 20_000);
        let b = build(kind, 3, 20_000);
        assert_eq!(a.prompt, b.prompt);
        assert_ne!(a.prompt, build(kind, 4, 20_000).prompt);
        assert!(
            a.prompt.contains(&a.answer),
            "{kind:?}: the fact is in the list"
        );
        assert!(
            a.prompt.len() >= 18_000 && a.prompt.len() < 24_000,
            "{}",
            a.prompt.len()
        );
    }
}

#[test]
fn the_needles_name_and_code_appear_once_in_a_record_and_once_in_the_question() {
    let task = build(Kind::Needle, 9, 30_000);
    let code_hits = task.prompt.matches(&task.answer).count();
    assert_eq!(code_hits, 1, "no look-alike carries the answer");
}

#[test]
fn the_chain_has_three_facts_and_each_link_is_unique() {
    let task = build(Kind::MultiHop, 5, 30_000);
    assert_eq!(task.prompt.matches(&task.answer).count(), 1);
    let question = task.prompt.lines().last().unwrap();
    let person = question
        .rsplit("supervisor of ")
        .next()
        .unwrap()
        .trim_end_matches(" is?");
    assert_eq!(
        task.prompt
            .matches(&format!("The supervisor of {person} is"))
            .count(),
        1
    );
}

#[test]
fn replies_are_scored_by_their_digits() {
    assert!(passes("The code is 482913.", "482913"));
    assert!(passes("4 8 2 9 1 3", "482913"));
    assert!(!passes("The code is 482914.", "482913"));
    assert!(!passes("I could not find it.", "482913"));
}
