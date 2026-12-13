//! A separate test process keeps the language switch out of parallel unit tests.
use pled_harness_app::state::stats::CellStats;
use pled_harness_i18n::set_language;

#[test]
fn existing_turn_follows_language_switch() {
    set_language("en");
    let mut stats = CellStats::completed(3200, Some(85.2));
    if let CellStats::Completed { done, .. } = &mut stats {
        *done = chrono::NaiveTime::from_hms_opt(14, 5, 0).unwrap();
    }
    let english = stats.render();
    assert!(english.ends_with(" for 3.2s · done 2:05 PM · 85 tok/s"));

    set_language("ru");
    let russian = stats.render();
    let verb = russian
        .strip_suffix(" за 3.2s · закончил в 14:05 · 85 tok/s")
        .unwrap();
    assert!(!verb.is_ascii());

    set_language("en");
    assert_eq!(stats.render(), english);
}
