use rusqlite::{Connection, params};

use super::*;
use crate::schema::migrate;

fn migrated() -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    conn
}

fn session(conn: &Connection, id: &str, cwd: &str) {
    conn.execute(
        "INSERT INTO sessions (id, cwd, created_at, updated_at, model, effort, mode)
         VALUES (?1, ?2, 0, 0, 'p/m', 'high', 'build');",
        params![id, cwd],
    )
    .unwrap();
}

fn message(conn: &Connection, sid: &str, agent: &str, seq: i64, role: &str, hidden: bool, at: i64) {
    conn.execute(
        "INSERT INTO messages (session_id, agent_id, seq, role, content_json, hidden, created_at)
         VALUES (?1, ?2, ?3, ?4, '[]', ?5, ?6);",
        params![sid, agent, seq, role, i64::from(hidden), at],
    )
    .unwrap();
}

#[test]
fn turns_think_time_and_subagents_come_from_the_project_only() {
    let conn = migrated();
    session(&conn, "s1", "/p");
    session(&conn, "s2", "/other");
    // Turn 1: 3 requests (a hidden reminder does not start a turn), user back after 60 s.
    message(&conn, "s1", "main", 1, "user", false, 1_000);
    message(&conn, "s1", "main", 2, "assistant", false, 2_000);
    message(&conn, "s1", "main", 3, "tool", false, 2_100);
    message(&conn, "s1", "main", 4, "user", true, 2_200);
    message(&conn, "s1", "main", 5, "assistant", false, 3_000);
    message(&conn, "s1", "main", 6, "assistant", false, 4_000);
    message(&conn, "s1", "main", 7, "user", false, 64_000);
    // Turn 2 still running: not a sample.
    message(&conn, "s1", "main", 8, "assistant", false, 65_000);
    message(&conn, "s2", "main", 1, "user", false, 1);
    message(&conn, "s2", "main", 2, "assistant", false, 2);
    message(&conn, "s2", "main", 3, "user", false, 9_999_999);

    conn.execute(
        "INSERT INTO agents (id, session_id, name, kind, status, model, effort, started_at, finished_at)
         VALUES ('a1', 's1', 'agent-1', 'sub', 'finished', 'p/m', 'high', 10000, 70000),
                ('a2', 's1', 'agent-2', 'sub', 'running', 'p/m', 'high', 10000, NULL),
                ('a3', 's2', 'agent-1', 'sub', 'finished', 'p/m', 'high', 0, 5);",
        [],
    )
    .unwrap();
    message(&conn, "s1", "a1", 1, "user", false, 10_000);
    message(&conn, "s1", "a1", 2, "assistant", false, 20_000);
    message(&conn, "s1", "a1", 3, "assistant", false, 30_000);

    // A session can change provider without changing the model name. Old turns
    // must not migrate with it; a side request has no turn sample.
    conn.execute_batch(
        "INSERT INTO usage (session_id,agent_id,turn,input,output,created_at,economy_route,economy_requests)
         VALUES ('s1','main',1,10,5,4000,'p/m',3),
                ('s1','main',2,10,5,5000,NULL,NULL),
                ('s1','main',3,10,5,6000,'other/m',7),
                ('s2','main',1,10,5,7000,'p/m',99);
         UPDATE sessions SET model='other/m' WHERE id='s1';",
    ).unwrap();
    let samples = economy_samples(&conn, "/p", 100).unwrap();
    assert_eq!(samples.requests_per_turn["p/m"], [3]);
    assert_eq!(samples.requests_per_turn["other/m"], [7]);
    assert_eq!(samples.think_ms, vec![60_000]);
    assert_eq!(samples.subagents.get("p/m"), Some(&vec![(60_000, 2)]));
}
