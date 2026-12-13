use super::*;
use crate::{Kind, NewEntry, Scope, ops, quant, vectors};

#[test]
fn migrating_v2_reclaims_hidden_blobs_without_deleting_notes_or_fts() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(V1).unwrap();
    conn.execute_batch(V2).unwrap();
    conn.pragma_update(None, "user_version", 2).unwrap();
    let blob = quant::quantize(&[1., 0., 0.]).unwrap();
    for id in ["keep", "forgotten", "replaced"] {
        ops::insert(&conn, id, &NewEntry::new(Kind::Fact, id, "travel"), 1).unwrap();
        conn.execute(
            "INSERT INTO memory_embeddings VALUES (?1, 'm', 3, ?2)",
            rusqlite::params![id, blob],
        )
        .unwrap();
    }
    ops::soft_delete(&conn, "forgotten", 2).unwrap();
    ops::supersede(&conn, "replaced", "keep", 2).unwrap();
    migrate(&conn).unwrap();
    assert_eq!(ops::count_all(&conn).unwrap(), 3);
    let hits = ops::search(&conn, Scope::Global, "travel", None, 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].0.id, "keep");
    assert_eq!(vectors::counts(&conn, Some("m")).unwrap(), (1, 0));
    let bytes: usize = conn
        .query_row(
            "SELECT SUM(length(vector)) FROM memory_embeddings",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(bytes, 7);
}
