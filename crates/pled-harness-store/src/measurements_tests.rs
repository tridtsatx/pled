use super::*;

#[test]
fn measurements_are_bounded_per_session_and_deleted_with_it() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("meter.db");
    let mut conn = Connection::open(&path).unwrap();
    crate::schema::migrate(&mut conn).unwrap();
    conn.execute_batch(
        "PRAGMA foreign_keys=ON;
        INSERT INTO sessions (id,cwd,created_at,updated_at,model,effort,mode)
        VALUES ('a','.',0,0,'mock/m','low','build'), ('b','.',0,0,'mock/m','low','build');",
    )
    .unwrap();
    let tx = conn.transaction().unwrap();
    for i in 0..=LIMIT {
        append(
            &tx,
            "a",
            "main",
            &format!(r#"{{"type":"decision","context":{i}}}"#),
        )
        .unwrap();
    }
    append(&tx, "b", "main", r#"{"type":"decision","context":42}"#).unwrap();
    tx.commit().unwrap();
    let mut out = Vec::new();
    export(&path, &mut out).unwrap();
    let data = String::from_utf8(out).unwrap();
    let mut rows = data
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap());
    assert_eq!(rows.next().unwrap()["type"], "truncated");
    assert_eq!(rows.next().unwrap()["context"], 1);
    assert_eq!(rows.count(), LIMIT);
    conn.execute("DELETE FROM sessions WHERE id='a'", [])
        .unwrap();
    let mut out = Vec::new();
    export(&path, &mut out).unwrap();
    let row: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(row["session_id"], "b");
    assert_eq!(row["context"], 42);
}

#[test]
fn measurements_export_does_not_create_or_migrate_a_store() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("old.db");
    assert!(export(&path, Vec::new()).is_err());
    assert!(!path.exists());
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("PRAGMA user_version=21;").unwrap();
    assert!(export(&path, Vec::new()).is_err());
    assert_eq!(crate::schema::schema_version(&conn).unwrap(), 21);
}
