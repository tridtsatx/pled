use super::*;

fn seeded(cmds: &[&str]) -> InputHistory {
    let mut history = InputHistory::default();
    for cmd in cmds {
        history.record(cmd);
    }
    history
}

#[test]
fn up_walks_back_and_stops_at_the_oldest() {
    let mut history = seeded(&["ls", "git status", "cargo test"]);
    assert_eq!(history.prev("!").as_deref(), Some("!cargo test"));
    assert_eq!(history.prev("!cargo test").as_deref(), Some("!git status"));
    assert_eq!(history.prev("").as_deref(), Some("!ls"));
    assert_eq!(history.prev(""), None);
    assert!(history.is_browsing());
}

#[test]
fn down_returns_to_the_saved_draft() {
    let mut history = seeded(&["ls", "pwd"]);
    assert_eq!(history.next(), None, "Down outside browsing is a no-op");
    history.prev("!gre");
    history.prev("!pwd");
    assert_eq!(history.next().as_deref(), Some("!pwd"));
    assert_eq!(history.next().as_deref(), Some("!gre"));
    assert!(!history.is_browsing());
    assert_eq!(history.next(), None);
}

#[test]
fn empty_history_recalls_nothing() {
    let mut history = InputHistory::default();
    assert_eq!(history.prev("!"), None);
    assert!(!history.is_browsing());
}

#[test]
fn record_dedupes_and_moves_repeats_to_the_newest_slot() {
    let history = seeded(&["ls", "pwd", "ls", "  ", ""]);
    assert_eq!(history.entries(), ["pwd", "ls"]);
}

#[test]
fn record_is_capped() {
    let mut history = InputHistory::default();
    for i in 0..(pled_harness_app::bash::BASH_HISTORY_CAP + 20) {
        history.record(&format!("cmd {i}"));
    }
    assert_eq!(
        history.entries().len(),
        pled_harness_app::bash::BASH_HISTORY_CAP
    );
    assert_eq!(history.entries().first().copied(), Some("cmd 20"));
}

#[test]
fn seed_keeps_only_bang_lines_and_puts_this_run_last() {
    let mut history = seeded(&["typed now"]);
    history.seed(vec![
        "a prompt".into(),
        "!old".into(),
        "!typed now".into(),
        "!newer".into(),
    ]);
    assert_eq!(history.entries(), ["old", "newer", "typed now"]);
}

#[test]
fn recording_ends_browsing() {
    let mut history = seeded(&["ls"]);
    history.prev("!");
    history.record("pwd");
    assert!(!history.is_browsing());
    assert_eq!(history.prev("!").as_deref(), Some("!pwd"));
}

#[test]
fn caret_line_tests_use_logical_lines() {
    let text = "!echo a\nb";
    assert!(caret_on_first_line(text, 3));
    assert!(!caret_on_first_line(text, 9));
    assert!(!caret_on_last_line(text, 3));
    assert!(caret_on_last_line(text, 9));
    assert!(caret_on_first_line("!ls", 3) && caret_on_last_line("!ls", 3));
}

#[test]
fn an_edited_entry_ends_browsing_so_down_keeps_the_edit() {
    let mut history = seeded(&["ls", "pwd"]);
    history.prev("!");
    history.sync("!pwd");
    assert!(history.is_browsing(), "untouched entry keeps browsing");
    history.sync("!pwd -L");
    assert!(!history.is_browsing());
    assert_eq!(history.next(), None);
    assert_eq!(history.prev("!pwd -L").as_deref(), Some("!pwd"));
}

#[test]
fn prompt_history_recalls_plain_text_and_skips_shell_lines() {
    let mut history = InputHistory::prompts();
    history.seed(vec!["first".into(), "!ls".into(), "second".into()]);
    assert_eq!(history.entries(), ["first", "second"]);
    assert_eq!(history.prev("").as_deref(), Some("second"));
    assert_eq!(history.prev("second").as_deref(), Some("first"));
    assert_eq!(history.prev("first"), None);
    assert_eq!(history.next().as_deref(), Some("second"));
    assert_eq!(history.next().as_deref(), Some(""));
    assert!(!history.is_browsing());
}

#[test]
fn prompt_history_stops_browsing_once_the_text_is_edited() {
    let mut history = InputHistory::prompts();
    history.record("alpha");
    history.record("beta");
    assert_eq!(history.prev("").as_deref(), Some("beta"));
    history.sync("beta edited");
    assert!(!history.is_browsing());
    assert_eq!(history.next(), None, "Down never throws the edit away");
}
