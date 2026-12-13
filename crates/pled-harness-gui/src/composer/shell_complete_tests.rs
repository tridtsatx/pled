use super::*;

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn token_is_the_word_before_the_caret_after_the_bang() {
    assert_eq!(token_before_caret("!cat src/ma", 11), Some((5, "src/ma")));
    assert_eq!(token_before_caret("!ls", 3), Some((1, "ls")));
    assert_eq!(token_before_caret("!ls ", 4), Some((4, "")));
    assert_eq!(token_before_caret("!", 1), Some((1, "")));
    assert_eq!(token_before_caret("!ls\nca", 6), Some((4, "ca")));
}

#[test]
fn token_stops_at_the_caret_not_the_end() {
    assert_eq!(token_before_caret("!cat READ more", 9), Some((5, "READ")));
}

#[test]
fn token_rejects_a_caret_before_the_command_or_inside_a_char() {
    assert_eq!(token_before_caret("!ls", 0), None);
    assert_eq!(token_before_caret("!é", 2), None);
}

#[test]
fn common_prefix_is_char_aware() {
    assert_eq!(
        common_prefix(&strings(&["src/main.rs", "src/lib.rs"])),
        "src/"
    );
    assert_eq!(common_prefix(&strings(&["éa", "éb"])), "é");
    assert_eq!(common_prefix(&strings(&["abc"])), "abc");
    assert_eq!(common_prefix(&strings(&["a", "b"])), "");
    assert_eq!(common_prefix(&[]), "");
}

#[test]
fn a_single_match_is_inserted_without_a_cycle() {
    let plan = first_tab("RE", strings(&["README.md"])).expect("plan");
    assert_eq!(plan.text, "README.md");
    assert_eq!(plan.cycle, None);
}

#[test]
fn no_matches_plan_nothing() {
    assert_eq!(first_tab("zz", Vec::new()), None);
}

#[test]
fn several_matches_extend_to_the_common_prefix_then_cycle_from_the_first() {
    let plan = first_tab("s", strings(&["src/", "srv/", "sra"])).expect("plan");
    assert_eq!(plan.text, "sr");
    let mut cycle = plan.cycle.expect("cycle");
    assert_eq!(cycle.step(), "src/");
    assert_eq!(cycle.step(), "srv/");
    assert_eq!(cycle.step(), "sra");
    assert_eq!(cycle.step(), "src/", "wraps around");
}

#[test]
fn when_the_prefix_adds_nothing_the_first_match_goes_in_and_cycling_continues_after_it() {
    let plan = first_tab("sr", strings(&["src/", "srv/"])).expect("plan");
    assert_eq!(plan.text, "src/");
    let mut cycle = plan.cycle.expect("cycle");
    assert_eq!(cycle.step(), "srv/");
    assert_eq!(cycle.step(), "src/");
}

#[test]
fn a_full_listing_may_be_cut_short_so_its_common_prefix_is_not_trusted() {
    let many: Vec<String> = (0..MAX_COMPLETIONS).map(|i| format!("aa{i:02}")).collect();
    let plan = first_tab("a", many).expect("plan");
    assert_eq!(plan.text, "aa00", "no extension to the shared `aa`");
}

#[test]
fn an_armed_cycle_is_only_valid_for_the_draft_it_left() {
    let armed = ArmedCycle {
        cycle: first_tab("s", strings(&["src/", "srv/"]))
            .expect("plan")
            .cycle
            .expect("cycle"),
        start: 5,
        text: "!ls sr".into(),
        caret: 6,
    };
    assert!(armed.matches("!ls sr", 6));
    assert!(!armed.matches("!ls sr", 5));
    assert!(!armed.matches("!ls srx", 7));
}
