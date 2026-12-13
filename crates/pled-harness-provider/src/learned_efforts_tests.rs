use pled_harness_types::Effort;

use super::*;

#[test]
fn records_and_reads_back_per_provider_and_model() {
    let ladders = LearnedLadders::default();
    ladders.record(
        "qwen",
        "glm-9",
        vec![Effort::Low, Effort::High, Effort::Max],
    );
    assert_eq!(
        ladders.get("qwen", "glm-9"),
        Some(vec![Effort::Low, Effort::High, Effort::Max])
    );
    assert_eq!(ladders.get("other", "glm-9"), None);
    ladders.record("qwen", "glm-9", vec![]);
    assert!(
        ladders.get("qwen", "glm-9").is_some(),
        "an empty list is no ladder"
    );
}

#[test]
fn the_oldest_ladder_goes_first_past_the_cap() {
    let ladders = LearnedLadders::default();
    for n in 0..MAX_LADDERS + 3 {
        ladders.record("p", &format!("m{n}"), vec![Effort::High]);
    }
    assert_eq!(ladders.get("p", "m0"), None);
    assert_eq!(ladders.get("p", "m2"), None);
    assert!(ladders.get("p", "m3").is_some());
    assert!(ladders.get("p", &format!("m{}", MAX_LADDERS + 2)).is_some());
}

#[test]
fn ladders_survive_a_restart_through_the_file() {
    let dir = std::env::temp_dir().join(format!("pled-ladders-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(FILE_NAME);
    let first = LearnedLadders::default();
    first.use_file(path.clone());
    first.record(
        "qwen",
        "qwen4-max",
        vec![Effort::Low, Effort::High, Effort::XHigh],
    );
    let second = LearnedLadders::default();
    second.use_file(path);
    assert_eq!(
        second.get("qwen", "qwen4-max"),
        Some(vec![Effort::Low, Effort::High, Effort::XHigh])
    );
    std::fs::remove_dir_all(dir).unwrap();
}
