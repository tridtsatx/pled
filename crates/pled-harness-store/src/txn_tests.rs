use super::Txn;
use rusqlite::Connection;

fn table(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM t;", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn a_lone_query_commits_its_own_transaction() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE t (v INTEGER);").unwrap();
    let tx = Txn::open(&mut conn).unwrap();
    tx.execute("INSERT INTO t VALUES (1);", []).unwrap();
    tx.commit().unwrap();
    assert_eq!(table(&conn), 1);
    assert!(conn.is_autocommit());
}

#[test]
fn a_dropped_unit_of_work_leaves_nothing_behind() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE t (v INTEGER);").unwrap();
    let tx = Txn::open(&mut conn).unwrap();
    tx.execute("INSERT INTO t VALUES (1);", []).unwrap();
    drop(tx);
    assert_eq!(table(&conn), 0);
    assert!(conn.is_autocommit());
}

#[test]
fn a_query_inside_a_batch_gets_a_savepoint_that_commits_into_the_batch() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE t (v INTEGER); BEGIN;")
        .unwrap();

    let tx = Txn::open(&mut conn).unwrap();
    tx.execute("INSERT INTO t VALUES (1);", []).unwrap();
    tx.commit().unwrap();
    assert!(
        !conn.is_autocommit(),
        "committing a nested savepoint must leave the batch open"
    );

    // The batch is still open, so the rows are not visible from outside it.
    let visible: i64 = conn
        .query_row("SELECT COUNT(*) FROM t;", [], |row| row.get(0))
        .unwrap();
    assert_eq!(visible, 1, "the writer reads through the same connection");

    conn.execute_batch("COMMIT;").unwrap();
    assert!(conn.is_autocommit());
}

#[test]
fn a_failed_query_inside_a_batch_rolls_back_only_itself() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE t (v INTEGER NOT NULL);")
        .unwrap();
    conn.execute_batch("BEGIN; INSERT INTO t VALUES (1);")
        .unwrap();

    let failed = Txn::open(&mut conn).unwrap();
    failed
        .execute("INSERT INTO t VALUES (NULL);", [])
        .unwrap_err();
    drop(failed);

    conn.execute_batch("INSERT INTO t VALUES (2);").unwrap();
    conn.execute_batch("COMMIT;").unwrap();
    assert_eq!(table(&conn), 2, "the batch kept both good rows");
}
