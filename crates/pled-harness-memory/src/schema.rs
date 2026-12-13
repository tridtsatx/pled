//! Schema of one scope database (`user_version` tracks the version). Idempotent so two
//! processes migrating at once are safe.

use rusqlite::Connection;

pub const SCHEMA_VERSION: i32 = 3;

#[cfg(test)]
#[path = "schema_tests.rs"]
mod tests;

const V1: &str = r#"
BEGIN IMMEDIATE;
CREATE TABLE IF NOT EXISTS memory_entries (
    seq              INTEGER PRIMARY KEY AUTOINCREMENT,
    id               TEXT NOT NULL UNIQUE,
    kind             TEXT NOT NULL,
    title            TEXT NOT NULL,
    title_norm       TEXT NOT NULL,
    text             TEXT NOT NULL,
    tags             TEXT NOT NULL DEFAULT '',
    pinned           INTEGER NOT NULL DEFAULT 0,
    created_ms       INTEGER NOT NULL,
    updated_ms       INTEGER NOT NULL,
    last_recalled_ms INTEGER NOT NULL DEFAULT 0,
    recall_count     INTEGER NOT NULL DEFAULT 0,
    source           TEXT,
    superseded_by    TEXT,
    deleted_ms       INTEGER
);
CREATE INDEX IF NOT EXISTS memory_entries_title_norm ON memory_entries(title_norm);
CREATE INDEX IF NOT EXISTS memory_entries_updated ON memory_entries(updated_ms);

CREATE VIRTUAL TABLE IF NOT EXISTS memory_fts USING fts5(
    title, text, tags,
    content='memory_entries', content_rowid='seq',
    tokenize='unicode61 remove_diacritics 2'
);

CREATE TRIGGER IF NOT EXISTS memory_ai AFTER INSERT ON memory_entries BEGIN
    INSERT INTO memory_fts(rowid, title, text, tags) VALUES (new.seq, new.title, new.text, new.tags);
END;
CREATE TRIGGER IF NOT EXISTS memory_ad AFTER DELETE ON memory_entries BEGIN
    INSERT INTO memory_fts(memory_fts, rowid, title, text, tags) VALUES ('delete', old.seq, old.title, old.text, old.tags);
END;
CREATE TRIGGER IF NOT EXISTS memory_au AFTER UPDATE OF title, text, tags ON memory_entries BEGIN
    INSERT INTO memory_fts(memory_fts, rowid, title, text, tags) VALUES ('delete', old.seq, old.title, old.text, old.tags);
    INSERT INTO memory_fts(rowid, title, text, tags) VALUES (new.seq, new.title, new.text, new.tags);
END;

COMMIT;
"#;

/// V2: the semantic layer (see embed.rs). Any v1 `memory_embeddings` table is dropped: it
/// held f32 blobs, and nothing ever filled it (no embedder shipped). `vector` is the int8
/// blob of `quant.rs`; a row is valid only for the `embedder_id` and `dim` it was made with.
const V2: &str = r#"
DROP TABLE IF EXISTS memory_embeddings;
CREATE TABLE memory_embeddings (
    entry_id    TEXT NOT NULL REFERENCES memory_entries(id) ON DELETE CASCADE,
    embedder_id TEXT NOT NULL,
    dim         INTEGER NOT NULL,
    vector      BLOB NOT NULL,
    PRIMARY KEY (entry_id, embedder_id)
);
CREATE INDEX memory_embeddings_embedder ON memory_embeddings(embedder_id);
"#;

/// Invalidate in the same statement that hides or edits a note. Keep the generation
/// even when no vectors remain: another connection may still be awaiting a response.
const V3: &str = r#"
CREATE TRIGGER memory_vector_invalidate AFTER UPDATE OF title, text, deleted_ms, superseded_by
ON memory_entries WHEN new.deleted_ms IS NOT NULL OR new.superseded_by IS NOT NULL
    OR old.title <> new.title OR old.text <> new.text BEGIN
    DELETE FROM memory_embeddings WHERE entry_id = old.id;
END;
DELETE FROM memory_embeddings WHERE NOT EXISTS (
    SELECT 1 FROM memory_entries e WHERE e.id = entry_id
    AND e.deleted_ms IS NULL AND e.superseded_by IS NULL
);
CREATE TABLE memory_vector_index (
    generation INTEGER NOT NULL,
    embedder_id TEXT NOT NULL,
    dim INTEGER NOT NULL
);
INSERT INTO memory_vector_index
    SELECT 0, embedder_id, dim FROM memory_embeddings ORDER BY rowid DESC LIMIT 1;
INSERT INTO memory_vector_index SELECT 0, '', 0 WHERE NOT EXISTS (SELECT 1 FROM memory_vector_index);
DELETE FROM memory_embeddings WHERE (embedder_id, dim) <> (SELECT embedder_id, dim FROM memory_vector_index);
"#;

pub fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    let version: i32 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
    if version >= SCHEMA_VERSION {
        return Ok(());
    }
    if version < 1 {
        conn.execute_batch(V1)?;
    }
    // The version is re-read under the write lock: two processes migrating at once must not
    // drop the table a faster one has just filled.
    conn.execute_batch("BEGIN IMMEDIATE;")?;
    let step = (|| {
        let now: i32 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
        if now < 2 {
            conn.execute_batch(V2)?;
        }
        if now < 3 {
            conn.execute_batch(V3)?;
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        Ok::<(), rusqlite::Error>(())
    })();
    match step {
        Ok(()) => conn.execute_batch("COMMIT;"),
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK;");
            Err(e)
        }
    }
}
