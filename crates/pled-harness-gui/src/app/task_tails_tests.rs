use super::*;

fn id(raw: &str) -> TaskId {
    TaskId::new(raw)
}

fn tail(text: &str) -> TaskTail {
    TaskTail {
        text: text.to_owned(),
        cut: false,
    }
}

#[test]
fn a_fetch_is_asked_once_and_kept() {
    let mut cache = TaskTailCache::default();
    assert!(cache.begin_fetch(&id("tsk_1")));
    assert!(!cache.begin_fetch(&id("tsk_1")), "already in flight");
    cache.insert(id("tsk_1"), tail("out"));
    assert!(!cache.begin_fetch(&id("tsk_1")), "already held");
    assert_eq!(
        cache.get(&id("tsk_1")).map(|t| t.text.as_str()),
        Some("out")
    );
}

#[test]
fn a_failed_fetch_may_be_asked_again() {
    let mut cache = TaskTailCache::default();
    assert!(cache.begin_fetch(&id("tsk_1")));
    cache.fail_fetch(&id("tsk_1"));
    assert!(cache.begin_fetch(&id("tsk_1")));
}

#[test]
fn a_task_that_ends_under_an_open_row_is_fetched_again() {
    let mut cache = TaskTailCache::default();
    // The row was expanded while the task ran: a snapshot was taken.
    assert!(cache.begin_fetch(&id("tsk_1")));
    cache.insert(id("tsk_1"), tail("half"));
    let version = cache.version();

    assert!(cache.on_ended(&id("tsk_1")), "asks for the final output");
    assert!(cache.get(&id("tsk_1")).is_none(), "the snapshot is stale");
    assert_ne!(cache.version(), version);
    cache.insert(id("tsk_1"), tail("whole"));
    assert_eq!(
        cache.get(&id("tsk_1")).map(|t| t.text.as_str()),
        Some("whole")
    );
}

#[test]
fn a_task_no_row_showed_is_not_fetched_when_it_ends() {
    let mut cache = TaskTailCache::default();
    assert!(!cache.on_ended(&id("tsk_9")));
    assert!(cache.is_empty());
}

#[test]
fn the_oldest_tail_goes_first() {
    let mut cache = TaskTailCache::default();
    for n in 0..=MAX_TASK_TAILS {
        let task = id(&format!("tsk_{n}"));
        cache.begin_fetch(&task);
        cache.insert(task, tail("x"));
    }
    assert_eq!(cache.len(), MAX_TASK_TAILS);
    assert!(cache.get(&id("tsk_0")).is_none());
    assert!(cache.get(&id(&format!("tsk_{MAX_TASK_TAILS}"))).is_some());
}

#[test]
fn clearing_forgets_everything() {
    let mut cache = TaskTailCache::default();
    cache.begin_fetch(&id("tsk_1"));
    cache.insert(id("tsk_1"), tail("x"));
    cache.clear();
    assert!(cache.is_empty());
    assert!(!cache.on_ended(&id("tsk_1")), "no longer wanted");
}

#[test]
fn a_line_beyond_the_shown_ones_marks_a_cut_tail() {
    let few: Vec<String> = ["a", "b"].map(str::to_owned).to_vec();
    assert!(!TaskTail::from_lines(&few).cut);

    let many: Vec<String> = (0..=TAIL_LINES).map(|n| format!("l{n}")).collect();
    let tail = TaskTail::from_lines(&many);
    assert!(tail.cut);
    assert!(tail.text.starts_with("l1\n"), "the extra line is not shown");
    assert!(tail.text.ends_with(&format!("l{TAIL_LINES}")));
    assert_eq!(tail.text.lines().count(), TAIL_LINES);
}

#[test]
fn an_oversized_tail_keeps_the_end_from_a_whole_line() {
    let line = format!("{}é", "x".repeat(1023));
    let lines: Vec<String> = std::iter::repeat_n(line.clone(), 60).collect();
    let tail = TaskTail::from_lines(&lines);
    assert!(tail.cut);
    assert!(tail.text.len() <= MAX_TAIL_BYTES);
    assert!(tail.text.starts_with("xxx"), "starts on a line");
    assert!(tail.text.ends_with(&line));
}

#[test]
fn unavailable_tail_stops_loading_until_retry_or_end() {
    let mut cache = TaskTailCache::default();
    let task = id("tsk_unavail");
    assert!(cache.begin_fetch(&task));
    let v0 = cache.version();
    cache.mark_unavailable(task.clone(), Some("task not found".to_owned()));
    assert_ne!(cache.version(), v0);
    assert!(cache.get(&task).is_none());
    assert_eq!(
        cache.state(&task),
        Some(&TaskTailState::Unavailable(Some(
            "task not found".to_owned()
        )))
    );
    // Passive fetch does not spin on a cached unavailable entry.
    assert!(!cache.begin_fetch(&task));
    // Explicit retry clears unavailable and re-issues the fetch.
    assert!(cache.retry_fetch(&task));
    assert!(cache.state(&task).is_none());
    // Ending also clears unavailable and re-issues when wanted.
    cache.mark_unavailable(task.clone(), None);
    assert!(cache.on_ended(&task));
    assert!(cache.state(&task).is_none());
}
