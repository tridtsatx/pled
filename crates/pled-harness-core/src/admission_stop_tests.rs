use pled_harness_store::queries::TERMINAL_ERROR_MAX_CHARS;
use pled_harness_types::TurnStop;

use super::{AdmissionStop, turn_stop_from_stored};

#[test]
fn every_stored_string_parses_back_to_itself() {
    for stop in [
        AdmissionStop::Completed,
        AdmissionStop::Interrupted,
        AdmissionStop::failed("provider 503"),
        AdmissionStop::Recovered,
    ] {
        assert_eq!(
            AdmissionStop::parse(stop.as_str(), stop.error_message()),
            Some(stop)
        );
    }
    assert_eq!(AdmissionStop::parse("cancelled", None), None);
    assert_eq!(AdmissionStop::parse("", None), None);
}

#[test]
fn stored_states_read_back_as_the_turn_they_recorded() {
    assert_eq!(
        turn_stop_from_stored(Some("completed"), None),
        TurnStop::Completed
    );
    assert_eq!(
        turn_stop_from_stored(Some("recovered"), None),
        TurnStop::Completed
    );
    assert_eq!(
        turn_stop_from_stored(Some("interrupted"), None),
        TurnStop::Interrupted
    );
    assert_eq!(
        turn_stop_from_stored(Some("failed"), Some("rate limit exceeded")),
        TurnStop::Failed {
            message: "rate limit exceeded".into(),
        }
    );
}

#[test]
fn failed_stop_falls_back_when_stored_error_is_missing_or_empty() {
    assert_eq!(
        AdmissionStop::from_stored(Some("failed"), None).into_turn_stop(),
        TurnStop::Failed {
            message: "admitted turn failed".into(),
        }
    );
    assert_eq!(
        AdmissionStop::from_stored(Some("failed"), Some("")).into_turn_stop(),
        TurnStop::Failed {
            message: "admitted turn failed".into(),
        }
    );
    assert_eq!(AdmissionStop::Failed(String::new()).error_message(), None);
    assert_eq!(
        AdmissionStop::Failed(String::new()).into_turn_stop(),
        TurnStop::Failed {
            message: "admitted turn failed".into(),
        }
    );
}

#[test]
fn unknown_or_missing_stop_is_not_a_success() {
    assert!(matches!(
        turn_stop_from_stored(None, None),
        TurnStop::Failed { .. }
    ));
    assert!(matches!(
        turn_stop_from_stored(Some("from-the-future"), None),
        TurnStop::Failed { .. }
    ));
}

#[test]
fn turn_stop_round_trips_through_stored_stop_and_error() {
    for stop in [
        TurnStop::Completed,
        TurnStop::Interrupted,
        TurnStop::Failed {
            message: "boom: upstream timeout".into(),
        },
    ] {
        let persisted = AdmissionStop::from_turn(&stop);
        let back = turn_stop_from_stored(Some(persisted.as_str()), persisted.error_message());
        assert_eq!(back, stop, "{persisted:?}");
    }
}

#[test]
fn failed_error_message_is_bounded_on_utf8_char_boundary() {
    let oversized = "é".repeat(TERMINAL_ERROR_MAX_CHARS + 128);
    let from_turn = AdmissionStop::from_turn(&TurnStop::Failed {
        message: oversized.clone(),
    });
    let err = from_turn.error_message().expect("failed error");
    assert_eq!(err.chars().count(), TERMINAL_ERROR_MAX_CHARS);
    assert!(oversized.starts_with(err));

    // Even direct construction of an oversized Failed variant returns a bounded slice.
    let direct = AdmissionStop::Failed(oversized.clone());
    let direct_err = direct.error_message().expect("direct failed error");
    assert_eq!(direct_err.chars().count(), TERMINAL_ERROR_MAX_CHARS);
    assert!(oversized.starts_with(direct_err));

    // Reading an oversized stored error also bounds the reconstructed TurnStop.
    let TurnStop::Failed { message } = turn_stop_from_stored(Some("failed"), Some(&oversized))
    else {
        panic!("expected Failed");
    };
    assert_eq!(message.chars().count(), TERMINAL_ERROR_MAX_CHARS);
    assert!(oversized.starts_with(&message));
}
