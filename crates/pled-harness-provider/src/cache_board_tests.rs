use pled_harness_types::cache_evidence::CacheObservation;

use super::*;

fn short_append(read: u64) -> CacheObservation {
    CacheObservation::Append {
        gap_secs: 3,
        expected_tokens: 10_000,
        read_tokens: read,
    }
}

#[test]
fn a_route_is_written_every_few_changes_and_at_once_for_a_lifetime_bound() {
    let board = CacheBoard::default();
    for i in 0..PERSIST_EVERY - 1 {
        // Alternating hit and miss keeps `p_hit` moving.
        assert_eq!(
            board.observe("p", "m", short_append(u64::from(i % 2) * 10_000), 1024),
            None,
            "change {i}"
        );
    }
    let row = board
        .observe("p", "m", short_append(0), 1024)
        .expect("the eighth change is written");
    assert_eq!(row.p_samples, PERSIST_EVERY);
    assert_eq!(board.get("p", "m"), Some(row));

    let bound = CacheObservation::Append {
        gap_secs: 400,
        expected_tokens: 10_000,
        read_tokens: 0,
    };
    let row = board
        .observe("p", "m", bound, 1024)
        .expect("a bound is written at once");
    assert_eq!(row.ttl_hi_secs, Some(400));
}

#[test]
fn an_observation_that_changes_nothing_is_not_written() {
    let board = CacheBoard::default();
    let tiny = CacheObservation::Append {
        gap_secs: 3,
        expected_tokens: 10,
        read_tokens: 0,
    };
    assert_eq!(board.observe("p", "m", tiny, 1024), None);
    assert_eq!(board.get("p", "m"), Some(CacheEvidence::default()));
}

#[test]
fn the_board_stops_taking_new_routes_at_the_cap() {
    let board = CacheBoard::default();
    for i in 0..MAX_ENTRIES {
        board.seed("p", &format!("m{i}"), CacheEvidence::default());
    }
    board.seed("p", "extra", CacheEvidence::default());
    assert_eq!(board.get("p", "extra"), None);
    assert_eq!(board.observe("p", "extra", short_append(0), 1024), None);
    // A route already there still takes observations.
    board.seed("p", "m0", CacheEvidence::default());
    assert!(board.get("p", "m0").is_some());
}
