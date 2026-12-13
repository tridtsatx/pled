use super::*;

fn id(raw: &str) -> TaskId {
    TaskId::new(raw)
}

fn tail(text: &str) -> TaskOutputTail {
    TaskOutputTail {
        text: text.to_owned(),
        cut: false,
    }
}

/// Asks for `task`, answers it, and returns nothing: the cache holds its tail.
fn fill(cache: &mut TaskOutputCache, task: &TaskId, text: &str) {
    assert!(cache.want(task));
    cache.insert(task.clone(), tail(text));
}

#[test]
fn a_task_is_asked_for_once_and_kept() {
    let mut cache = TaskOutputCache::default();
    assert!(cache.want(&id("tsk_1")));
    assert!(!cache.want(&id("tsk_1")), "already in flight");
    assert_eq!(cache.take_requests(), vec![id("tsk_1")]);
    assert!(cache.take_requests().is_empty(), "handed out once");
    cache.insert(id("tsk_1"), tail("out"));
    assert!(!cache.want(&id("tsk_1")), "already held");
    assert_eq!(
        cache.get(&id("tsk_1")).map(|t| t.text.as_str()),
        Some("out")
    );
}

#[test]
fn a_failed_read_leaves_an_empty_tail_instead_of_asking_every_frame() {
    let mut cache = TaskOutputCache::default();
    assert!(cache.want(&id("tsk_1")));
    cache.fail_fetch(&id("tsk_1"));
    assert_eq!(cache.get(&id("tsk_1")), Some(&TaskOutputTail::default()));
    assert!(!cache.want(&id("tsk_1")));
}

#[test]
fn a_cancelled_read_is_booked_again_by_the_next_frame() {
    let mut cache = TaskOutputCache::default();
    assert!(cache.want(&id("tsk_1")));
    cache.cancel(&id("tsk_1"));
    assert!(cache.want(&id("tsk_1")));
    cache.insert(id("tsk_1"), tail("x"));
    cache.cancel(&id("tsk_1"));
    assert!(cache.get(&id("tsk_1")).is_some(), "a held tail stays");
}

#[test]
fn reads_in_flight_are_capped_and_a_later_frame_asks_again() {
    let mut cache = TaskOutputCache::default();
    for n in 0..MAX_IN_FLIGHT {
        assert!(cache.want(&id(&format!("tsk_{n}"))));
    }
    assert!(!cache.want(&id("tsk_over")), "the pool is full");
    cache.insert(id("tsk_0"), tail("x"));
    assert!(cache.want(&id("tsk_over")), "a slot freed up");
}

#[test]
fn the_oldest_tail_goes_first() {
    let mut cache = TaskOutputCache::default();
    for n in 0..=MAX_TASK_TAILS {
        fill(&mut cache, &id(&format!("tsk_{n}")), "x");
    }
    assert_eq!(cache.len(), MAX_TASK_TAILS);
    assert!(cache.get(&id("tsk_0")).is_none());
    assert!(cache.get(&id(&format!("tsk_{MAX_TASK_TAILS}"))).is_some());
    assert!(
        cache.want(&id("tsk_0")),
        "an evicted tail is asked for again"
    );
}

#[test]
fn clearing_forgets_everything_and_drops_late_answers() {
    let mut cache = TaskOutputCache::default();
    fill(&mut cache, &id("tsk_1"), "x");
    assert!(cache.want(&id("tsk_2")));
    cache.clear();
    assert!(cache.is_empty());
    assert!(cache.take_requests().is_empty());
    cache.insert(id("tsk_2"), tail("late"));
    assert!(cache.is_empty(), "nobody is waiting for it any more");
    assert!(cache.want(&id("tsk_1")));
}

#[test]
fn a_line_beyond_the_shown_ones_marks_a_cut_tail() {
    let few: Vec<String> = ["a", "b"].map(str::to_owned).to_vec();
    assert!(!TaskOutputTail::from_lines(&few).cut);

    let many: Vec<String> = (0..=TAIL_LINES).map(|n| format!("l{n}")).collect();
    let tail = TaskOutputTail::from_lines(&many);
    assert!(tail.cut);
    assert!(tail.text.starts_with("l1\n"), "the extra line is not shown");
    assert!(tail.text.ends_with(&format!("l{TAIL_LINES}")));
    assert_eq!(tail.text.lines().count(), TAIL_LINES);
}

#[test]
fn an_oversized_tail_keeps_the_end_from_a_whole_line() {
    let line = format!("{}é", "x".repeat(1023));
    let lines: Vec<String> = std::iter::repeat_n(line.clone(), 60).collect();
    let tail = TaskOutputTail::from_lines(&lines);
    assert!(tail.cut);
    assert!(tail.text.len() <= MAX_TAIL_BYTES);
    assert!(tail.text.starts_with("xxx"), "starts on a line");
    assert!(tail.text.ends_with(&line));
}
