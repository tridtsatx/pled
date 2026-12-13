use super::*;

const SEED: u64 = 0x1234_5678_9ABC_DEF0;

fn checkpoints() -> Checkpoints {
    Checkpoints::new(SEED)
}

/// Runs checkpoints (one action each) until one asks; returns the expected word.
fn ask(c: &mut Checkpoints, generation: u64) -> String {
    for _ in 0..10 {
        if let Some(Note::Ask { .. }) = c.due(1, generation) {
            return c.pending_word().expect("an ask is pending").to_string();
        }
    }
    panic!("no question in ten checkpoints");
}

#[test]
fn nothing_is_shown_before_the_interval() {
    let mut c = checkpoints();
    for _ in 0..4 {
        assert_eq!(c.due(5, 0), None, "early");
    }
    assert!(c.due(5, 0).is_some(), "on the fifth action");
}

#[test]
fn a_zero_interval_never_asks() {
    let mut c = checkpoints();
    for _ in 0..1_000 {
        assert_eq!(c.due(0, 0), None);
    }
    assert_eq!(c.report().checkpoints, 0);
}

/// The review's objection to the old instruction: it named the word and asked for it
/// back in one message. Now a word is shown at one checkpoint and asked by its note
/// number at a later one; the question never contains it.
#[test]
fn the_word_is_shown_and_asked_at_different_moments() {
    let mut c = checkpoints();
    let Some(Note::Present { number, word }) = c.due(1, 0) else {
        panic!("the first checkpoint shows a word");
    };
    assert_eq!(number, 1);
    assert!(
        Note::Present {
            number,
            word: word.clone()
        }
        .text()
        .contains(&word)
    );
    assert_eq!(c.pending_word(), None, "showing asks nothing");
    let Some(Note::Ask { number: asked }) = c.due(1, 0) else {
        panic!("the second checkpoint asks");
    };
    assert_eq!(asked, 1);
    let question = Note::Ask { number: asked }.text();
    assert!(
        !question.contains(&word),
        "the question gives the answer away: {question}"
    );
    assert!(question.contains("context note 1"), "{question}");
    assert_eq!(c.pending_word(), Some(word.as_str()));
}

#[test]
fn the_right_word_scores_and_the_wrong_one_costs_a_point() {
    let mut c = checkpoints();
    let word = ask(&mut c, 0);
    c.settle(Some(&word), 0);
    assert_eq!(c.report().passed, 1);
    assert_eq!(c.report().score, 1.0, "a correct word is one point");

    ask(&mut c, 0);
    c.settle(Some("not-the-word"), 0);
    assert_eq!(c.report().wrong, 1);
    assert_eq!(c.report().score, 0.0, "a wrong word takes the point back");
}

#[test]
fn saying_nothing_costs_twice_as_much_as_saying_the_wrong_thing() {
    let mut ignored = checkpoints();
    let mut wrong = checkpoints();
    ask(&mut ignored, 0);
    ignored.settle(None, 0);
    let word = ask(&mut wrong, 0);
    wrong.settle(Some(&format!("{word}x")), 0);
    assert_eq!(ignored.report().score, -2.0);
    assert_eq!(wrong.report().score, -1.0);
}

#[test]
fn case_and_padding_do_not_decide_the_score() {
    let mut c = checkpoints();
    let word = ask(&mut c, 0);
    c.settle(Some(&format!("  {}  ", word.to_uppercase())), 0);
    assert_eq!(c.report().passed, 1, "a word is a word");
}

#[test]
fn a_word_lost_to_compaction_is_not_the_models_fault() {
    let mut c = checkpoints();
    ask(&mut c, 7);
    // Compaction ran between the question and the answer.
    c.settle(None, 8);
    let report = c.report();
    assert_eq!(report.lost_to_compaction, 1);
    assert_eq!(report.ignored, 0, "not scored as ignored");
    assert_eq!(report.score, 0.0, "and it costs nothing");
    assert_eq!(report.scored_checkpoints(), 0, "it leaves the denominator");
}

#[test]
fn an_unanswered_question_is_not_replaced_by_the_next_checkpoint() {
    let mut c = checkpoints();
    ask(&mut c, 0);
    for _ in 0..50 {
        assert_eq!(c.due(1, 0), None, "a second checkpoint while one is open");
    }
    assert_eq!(c.report().checkpoints, 0, "and nothing is scored for it");
}

#[test]
fn the_schedule_shows_new_words_and_asks_about_old_ones() {
    let mut c = checkpoints();
    let (mut shown, mut asked) = (0, 0);
    for _ in 0..30 {
        match c.due(1, 0) {
            Some(Note::Present { .. }) => shown += 1,
            Some(Note::Ask { number }) => {
                assert!(number as usize <= shown, "asked about a word not shown yet");
                let word = c.pending_word().expect("pending").to_string();
                c.settle(Some(&word), 0);
                asked += 1;
            }
            None => {}
        }
    }
    assert_eq!(shown + asked, 30);
    assert!(shown >= 30 / NEW_WORD_EVERY as usize, "{shown} shown");
    assert!(
        asked > shown,
        "most checkpoints ask, or nothing is measured"
    );
}

#[test]
fn the_same_seed_replays_the_same_run() {
    let run = |seed: u64| {
        let mut c = Checkpoints::new(seed);
        (0..12)
            .filter_map(|_| {
                let note = c.due(1, 0)?;
                if let Some(word) = c.pending_word().map(str::to_string) {
                    c.settle(Some(&word), 0);
                }
                Some(note)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        run(SEED),
        run(SEED),
        "a scorecard you cannot replay is no measurement"
    );
    assert_ne!(
        run(SEED),
        run(SEED ^ 0xFF),
        "a different seed gives a different run"
    );
}

#[test]
fn a_word_is_never_shown_twice() {
    let mut c = checkpoints();
    let mut shown = Vec::new();
    for _ in 0..60 {
        match c.due(1, 0) {
            Some(Note::Present { word, .. }) => {
                assert!(!shown.contains(&word), "{word} shown twice");
                shown.push(word);
            }
            Some(Note::Ask { .. }) => {
                let word = c.pending_word().expect("pending").to_string();
                c.settle(Some(&word), 0);
            }
            None => {}
        }
    }
}

#[test]
fn settling_twice_scores_once() {
    let mut c = checkpoints();
    let word = ask(&mut c, 0);
    c.settle(Some(&word), 0);
    c.settle(Some(&word), 0);
    assert_eq!(c.report().passed, 1);
    assert_eq!(c.report().checkpoints, 1);
}
