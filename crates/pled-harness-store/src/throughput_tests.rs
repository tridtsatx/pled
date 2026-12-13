use pled_harness_types::throughput::MEAN_SAMPLE_CAP;
use rusqlite::Connection;

use super::*;
use crate::schema::{SCHEMA_VERSION, migrate, schema_version};

fn migrated() -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    conn
}

#[test]
fn record_keeps_one_row_per_model_with_a_running_mean() {
    let mut conn = migrated();
    let first = record(&mut conn, "openai", "gpt-x", 100.0, 1)
        .unwrap()
        .unwrap();
    assert_eq!((first.tps, first.samples), (100.0, 1));
    let second = record(&mut conn, "openai", "gpt-x", 50.0, 2)
        .unwrap()
        .unwrap();
    assert_eq!((second.tps, second.samples), (75.0, 2));
    record(&mut conn, "opencode-go", "glm", 40.0, 3).unwrap();

    let mut rows = load_all(&conn).unwrap();
    rows.sort_by(|a, b| a.provider.cmp(&b.provider));
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].provider, "openai");
    assert_eq!((rows[0].tps, rows[0].samples), (75.0, 2));
}

#[test]
fn samples_stop_at_the_cap() {
    let mut conn = migrated();
    for i in 0..(MEAN_SAMPLE_CAP + 10) {
        record(&mut conn, "p", "m", 80.0, u64::from(i)).unwrap();
    }
    let rows = load_all(&conn).unwrap();
    assert_eq!(rows[0].samples, MEAN_SAMPLE_CAP);
    assert!((rows[0].tps - 80.0).abs() < 1e-9);
}

#[test]
fn a_rejected_sample_writes_nothing() {
    let mut conn = migrated();
    assert_eq!(record(&mut conn, "p", "m", f64::NAN, 1).unwrap(), None);
    assert!(load_all(&conn).unwrap().is_empty());
}

#[test]
fn the_table_is_capped_at_max_rows_dropping_the_stalest() {
    let mut conn = migrated();
    for i in 0..(MAX_ROWS + 3) {
        record(&mut conn, "p", &format!("m{i}"), 10.0, i as u64).unwrap();
    }
    let rows = load_all(&conn).unwrap();
    assert_eq!(rows.len() as i64, MAX_ROWS);
    assert!(rows.iter().all(|r| r.model != "m0" && r.model != "m2"));
    assert!(rows.iter().any(|r| r.model == format!("m{}", MAX_ROWS + 2)));
}

#[test]
fn migrate_v14_adds_the_table_to_a_v13_database() {
    let mut conn = migrated();
    conn.execute_batch("DROP TABLE model_throughput; PRAGMA user_version = 13;")
        .unwrap();
    migrate(&mut conn).unwrap();
    migrate(&mut conn).unwrap();
    assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);
    const { assert!(SCHEMA_VERSION >= 14) };
    record(&mut conn, "p", "m", 12.0, 1).unwrap();
    assert_eq!(load_all(&conn).unwrap().len(), 1);
}

#[tokio::test]
async fn store_round_trips_through_the_writer() {
    let store = Store::open_in_memory().unwrap();
    let row = store
        .record_model_throughput("openai", "gpt-x", 64.0)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.samples, 1);
    let rows = store.model_throughputs().await.unwrap();
    assert_eq!(rows, vec![row]);
}
