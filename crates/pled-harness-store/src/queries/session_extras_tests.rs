use pled_harness_types::{FusionPick, ModelRoute};

use super::SessionExtras;

fn pick() -> FusionPick {
    FusionPick {
        lead: ModelRoute::new("devin", "claude-opus-5"),
        sidekick: ModelRoute::new("devin", "swe-2"),
    }
}

#[test]
fn a_row_written_before_fusion_existed_has_no_extras() {
    // `meta_json` was always NULL until Fusion started using it.
    assert!(SessionExtras::from_json(None).fusion.is_none());
    // A document without the key, as a future writer of another key would leave it.
    assert!(SessionExtras::from_json(Some("{}")).fusion.is_none());
    assert!(
        SessionExtras::from_json(Some(r#"{"other":1}"#))
            .fusion
            .is_none()
    );
}

#[test]
fn nothing_to_store_is_sql_null() {
    assert_eq!(SessionExtras::default().to_json(), None);
}

#[test]
fn the_pair_round_trips_through_the_document() {
    let extras = SessionExtras {
        fusion: Some(pick()),
    };
    let json = extras.to_json().expect("a pair is stored");
    assert_eq!(SessionExtras::from_json(Some(&json)).fusion, Some(pick()));
}

#[test]
fn a_damaged_document_reads_as_empty_instead_of_losing_the_row() {
    assert!(SessionExtras::from_json(Some("{not json")).fusion.is_none());
    // A pair with a missing half is damaged too, not half a pair.
    let half = r#"{"fusion":{"lead":{"provider":"devin","model":"m"}}}"#;
    assert!(SessionExtras::from_json(Some(half)).fusion.is_none());
}
