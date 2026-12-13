use pled_harness_types::PathKind;

use super::*;

fn stat(asked: &str) -> PathStat {
    PathStat {
        asked: asked.into(),
        path: format!("/work/{asked}"),
        kind: PathKind::File,
        bytes: 1,
        entries: 0,
        entries_capped: false,
    }
}

#[test]
fn asks_each_path_once_and_records_the_answer() {
    let mut stats = PathStats::default();
    let ask = stats.begin(["a.rs", "b.rs", "a.rs"]).concat();
    assert_eq!(ask, vec!["a.rs".to_owned(), "b.rs".to_owned()]);
    assert!(stats.begin(["a.rs"]).is_empty(), "in flight");
    let before = stats.generation();
    stats.land(ask, vec![stat("a.rs")]);
    assert!(stats.generation() > before);
    assert_eq!(
        stats.get("a.rs").map(|s| s.path.as_str()),
        Some("/work/a.rs")
    );
    assert!(stats.get("b.rs").is_none(), "missing");
    assert!(stats.begin(["a.rs", "b.rs"]).is_empty(), "both known");
}

#[test]
fn a_cleared_cache_ignores_late_answers_and_asks_again() {
    let mut stats = PathStats::default();
    let ask = stats.begin(["a.rs"]).concat();
    stats.clear();
    stats.land(ask, vec![stat("a.rs")]);
    assert!(stats.get("a.rs").is_none());
    assert_eq!(stats.begin(["a.rs"]), vec![vec!["a.rs".to_owned()]]);
}

#[test]
fn requests_hold_at_most_the_daemon_cap_and_the_cache_stays_bounded() {
    let mut stats = PathStats::default();
    let names: Vec<String> = (0..MAX_KNOWN + 100).map(|n| format!("f{n}")).collect();
    let requests = stats.begin(names.iter().map(String::as_str));
    assert!(requests.iter().all(|ask| ask.len() <= MAX_STAT_PATHS));
    assert_eq!(requests.iter().map(Vec::len).sum::<usize>(), names.len());
    for ask in requests {
        stats.fail(ask);
    }
    assert_eq!(stats.known.len(), MAX_KNOWN);
    assert!(stats.get("f0").is_none());
}
