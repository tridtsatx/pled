use pled_harness_types::TurnStop;

use super::{AdmissionStop, turn_stop_from_stored};

const ALL: [AdmissionStop; 4] = [
    AdmissionStop::Completed,
    AdmissionStop::Interrupted,
    AdmissionStop::Failed,
    AdmissionStop::Recovered,
];

#[test]
fn every_stored_string_parses_back_to_itself() {
    for stop in ALL {
        assert_eq!(AdmissionStop::parse(stop.as_str()), Some(stop));
    }
    assert_eq!(AdmissionStop::parse("cancelled"), None);
    assert_eq!(AdmissionStop::parse(""), None);
}

#[test]
fn stored_states_read_back_as_the_turn_they_recorded() {
    assert_eq!(
        turn_stop_from_stored(Some("completed")),
        TurnStop::Completed
    );
    assert_eq!(
        turn_stop_from_stored(Some("recovered")),
        TurnStop::Completed
    );
    assert_eq!(
        turn_stop_from_stored(Some("interrupted")),
        TurnStop::Interrupted
    );
    assert!(matches!(
        turn_stop_from_stored(Some("failed")),
        TurnStop::Failed { .. }
    ));
}

#[test]
fn unknown_or_missing_stop_is_not_a_success() {
    assert!(matches!(
        turn_stop_from_stored(None),
        TurnStop::Failed { .. }
    ));
    assert!(matches!(
        turn_stop_from_stored(Some("from-the-future")),
        TurnStop::Failed { .. }
    ));
}

#[test]
fn turn_stop_round_trips_through_the_stored_string() {
    for stop in [
        TurnStop::Completed,
        TurnStop::Interrupted,
        TurnStop::Failed {
            message: "boom".into(),
        },
    ] {
        let stored = AdmissionStop::from_turn(&stop).as_str();
        let back = turn_stop_from_stored(Some(stored));
        assert_eq!(
            std::mem::discriminant(&back),
            std::mem::discriminant(&stop),
            "{stored}"
        );
    }
}
