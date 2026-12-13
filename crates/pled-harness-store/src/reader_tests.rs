use std::time::Duration;

use super::{ReadOutcome, Reader};
use crate::Store;

/// A read past its budget is interrupted and reported, and the connection
/// serves the next read normally.
#[tokio::test]
async fn a_read_past_its_budget_is_interrupted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pled.db");
    let store = Store::open(&path).unwrap();
    let reader = Reader::new(path, Duration::from_millis(400));

    let long = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c LIMIT 50000000) \
                SELECT count(*) FROM c;";
    let outcome = reader
        .read(Duration::ZERO, |conn| {
            Ok(conn.query_row(long, [], |row| row.get::<_, i64>(0))?)
        })
        .unwrap();
    assert!(matches!(outcome, ReadOutcome::OutOfTime));

    let outcome = reader
        .read(Duration::from_secs(5), |conn| {
            Ok(conn.query_row("SELECT 1;", [], |row| row.get::<_, i64>(0))?)
        })
        .unwrap();
    assert!(matches!(outcome, ReadOutcome::Done(1)));
    store.close().await;
}
