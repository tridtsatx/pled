//! Session plan persistence.

use pled_harness_types::{Plan, SessionId};
use rusqlite::{Connection, params};

use crate::StoreError;

pub fn save_plan(
    conn: &mut Connection,
    session: &SessionId,
    plan: &Plan,
) -> Result<(), StoreError> {
    let json = serde_json::to_string(plan)?;
    conn.execute(
        r#"
        INSERT INTO plans (session_id, version, json)
        VALUES (?1, ?2, ?3)
        ON CONFLICT(session_id) DO UPDATE SET
            version = excluded.version,
            json = excluded.json;
        "#,
        params![session.as_str(), plan.version as i64, json],
    )?;
    Ok(())
}

pub fn load_plan(conn: &Connection, session: &SessionId) -> Result<Plan, StoreError> {
    let mut stmt = conn.prepare_cached("SELECT json FROM plans WHERE session_id = ?1;")?;
    let mut rows = stmt.query(params![session.as_str()])?;
    if let Some(row) = rows.next()? {
        let json: String = row.get(0)?;
        let plan: Plan = serde_json::from_str(&json)?;
        Ok(plan)
    } else {
        Ok(Plan::default())
    }
}
