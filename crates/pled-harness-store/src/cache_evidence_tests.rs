use rusqlite::Connection;

use super::*;
use crate::schema::{SCHEMA_VERSION, migrate, schema_version};

fn migrated() -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    conn
}

/// v19 adds the cut read-back share; old rows get it from their counts (the cuts that
/// read nothing over all cuts), a row without cuts the neutral 1.
#[test]
fn migrate_v19_backfills_the_cut_share_from_old_counts() {
    let mut conn = migrated();
    conn.execute_batch(
        "ALTER TABLE cache_evidence DROP COLUMN cut_share;
         INSERT INTO cache_evidence (provider, model, p_hit, p_samples, ttl_lo, ttl_hi, cuts,
             cuts_exact, cuts_none, cut_lost_max, observations, updated_at)
         VALUES ('p', 'cut', 1.0, 5, NULL, NULL, 4, 2, 1, 0, 9, 1),
                ('p', 'none', 1.0, 5, NULL, NULL, 0, 0, 0, 0, 5, 2);
         PRAGMA user_version = 18;",
    )
    .unwrap();
    migrate(&mut conn).unwrap();
    assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);
    let rows = load_all(&conn).unwrap();
    let share = |model: &str| {
        rows.iter()
            .find(|r| r.model == model)
            .map(|r| r.evidence.cut_share)
            .unwrap()
    };
    assert_eq!(share("cut"), 0.75);
    assert_eq!(share("none"), 1.0);
}

fn evidence(observations: u32) -> CacheEvidence {
    CacheEvidence {
        p_hit: 0.75,
        p_samples: observations,
        ttl_lo_secs: Some(180),
        ttl_hi_secs: None,
        cuts: 3,
        cuts_exact: 2,
        cuts_none: 1,
        cut_lost_max: 96,
        observations,
        cut_share: 0.625,
    }
}

#[test]
fn a_route_keeps_one_row_that_round_trips() {
    let mut conn = migrated();
    save(&mut conn, "anthropic", "opus", &evidence(5), 1).unwrap();
    save(&mut conn, "anthropic", "opus", &evidence(9), 2).unwrap();
    save(&mut conn, "devin", "swe", &evidence(2), 3).unwrap();
    let rows = load_all(&conn).unwrap();
    assert_eq!(rows.len(), 2);
    let opus = rows.iter().find(|r| r.model == "opus").unwrap();
    assert_eq!(opus.evidence, evidence(9));
}

#[test]
fn a_write_that_saw_fewer_observations_does_not_replace_a_newer_row() {
    let mut conn = migrated();
    save(&mut conn, "p", "m", &evidence(9), 1).unwrap();
    save(&mut conn, "p", "m", &evidence(4), 2).unwrap();
    assert_eq!(load_all(&conn).unwrap()[0].evidence.observations, 9);
}

#[test]
fn the_table_is_capped_at_max_rows_dropping_the_stalest() {
    let mut conn = migrated();
    for i in 0..(MAX_ROWS + 3) {
        save(&mut conn, "p", &format!("m{i}"), &evidence(1), i as u64).unwrap();
    }
    let rows = load_all(&conn).unwrap();
    assert_eq!(rows.len() as i64, MAX_ROWS);
    assert!(rows.iter().all(|r| r.model != "m0" && r.model != "m2"));
    assert!(rows.iter().any(|r| r.model == format!("m{}", MAX_ROWS + 2)));
}

#[test]
fn migrate_v18_adds_the_table_to_a_v17_database() {
    let mut conn = migrated();
    conn.execute_batch("DROP TABLE cache_evidence; PRAGMA user_version = 17;")
        .unwrap();
    migrate(&mut conn).unwrap();
    migrate(&mut conn).unwrap();
    assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);
    const { assert!(SCHEMA_VERSION >= 18) };
    save(&mut conn, "p", "m", &evidence(1), 1).unwrap();
    assert_eq!(load_all(&conn).unwrap().len(), 1);
}

#[tokio::test]
async fn store_round_trips_through_the_writer() {
    let store = Store::open_in_memory().unwrap();
    store
        .save_cache_evidence("openai", "gpt-x", evidence(3))
        .await
        .unwrap();
    let rows = store.cache_evidences().await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].evidence, evidence(3));
}
