//! SQL over `memory_embeddings`: store, scan, evict, invalidate. Free functions over
//! `&Connection`, like `ops`.

use rusqlite::{Connection, params};

use crate::embed::MAX_VECTORS;
use crate::error::MemoryError;
use crate::ops::LIVE;
use crate::quant;

pub(crate) fn generation(conn: &Connection) -> Result<i64, MemoryError> {
    Ok(
        conn.query_row("SELECT generation FROM memory_vector_index", [], |r| {
            r.get(0)
        })?,
    )
}

pub(crate) fn check_generation(conn: &Connection, expected: i64) -> Result<(), MemoryError> {
    if generation(conn)? != expected {
        return Err(MemoryError::Embedder(
            "vector index changed during embedding".into(),
        ));
    }
    Ok(())
}

/// Select a vector space once, under the write lock. A rebuild fences even pending
/// responses for the same space. Returns (generation, number of discarded vectors).
pub(crate) fn activate(
    conn: &Connection,
    expected: i64,
    id: &str,
    dim: usize,
    rebuild: bool,
) -> Result<(i64, usize), MemoryError> {
    check_generation(conn, expected)?;
    let changed = conn.execute(
        "UPDATE memory_vector_index SET generation = generation + 1, embedder_id = ?1, dim = ?2 \
         WHERE ?3 OR embedder_id <> ?1 OR dim <> ?2",
        params![id, dim as i64, rebuild],
    )?;
    if changed == 0 {
        return Ok((expected, 0));
    }
    Ok((
        expected + 1,
        conn.execute("DELETE FROM memory_embeddings", [])?,
    ))
}

/// A delayed response may only fill a gap for the exact live input it describes.
pub(crate) fn insert(
    conn: &Connection,
    entry_id: &str,
    input: &str,
    embedder_id: &str,
    vector: &[f32],
) -> Result<usize, MemoryError> {
    let sql = format!(
        "INSERT INTO memory_embeddings (entry_id, embedder_id, dim, vector) \
         SELECT e.id, ?2, ?3, ?4 FROM memory_entries e \
         WHERE e.id = ?1 AND {LIVE} AND e.title || char(10) || e.text = ?5 \
         ON CONFLICT(entry_id, embedder_id) DO NOTHING"
    );
    Ok(conn.prepare_cached(&sql)?.execute(params![
        entry_id,
        embedder_id,
        vector.len() as i64,
        quant::quantize(vector)?,
        input
    ])?)
}

/// A new write takes precedence over the least recently updated indexed note.
pub(crate) fn evict(conn: &Connection) -> Result<(), MemoryError> {
    conn.execute(
        "DELETE FROM memory_embeddings WHERE rowid IN ( \
           SELECT m.rowid FROM memory_embeddings m JOIN memory_entries e ON e.id = m.entry_id \
           ORDER BY e.updated_ms ASC, m.rowid ASC \
           LIMIT MAX(0, (SELECT COUNT(*) FROM memory_embeddings) - ?1))",
        [MAX_VECTORS as i64],
    )?;
    Ok(())
}

pub(crate) fn remaining(conn: &Connection) -> Result<usize, MemoryError> {
    let n: usize = conn.query_row("SELECT COUNT(*) FROM memory_embeddings", [], |r| r.get(0))?;
    Ok(MAX_VECTORS.saturating_sub(n))
}

/// The migration, invalidation trigger and guarded inserts keep only live vectors.
pub(crate) fn counts(conn: &Connection, id: Option<&str>) -> Result<(usize, usize), MemoryError> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FILTER (WHERE embedder_id = ?1), COUNT(*) FROM memory_embeddings",
        [id],
        |r| {
            let current: usize = r.get(0)?;
            Ok((current, r.get::<_, usize>(1)? - current))
        },
    )?)
}

/// `(id, cosine)` of the live entries' vectors made by `embedder_id` at `query.len()`
/// dimensions, most recently updated entries first, at most [`MAX_VECTORS`] rows.
pub(crate) fn scan(
    conn: &Connection,
    embedder_id: &str,
    query: &[f32],
) -> Result<Vec<(String, f64)>, MemoryError> {
    let sql = format!(
        "SELECT m.entry_id, m.vector FROM memory_embeddings m \
         JOIN memory_entries e ON e.id = m.entry_id \
         WHERE m.embedder_id = ?1 AND m.dim = ?2 AND {LIVE} \
         ORDER BY e.updated_ms DESC LIMIT ?3"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(
        params![embedder_id, query.len() as i64, MAX_VECTORS as i64],
        |r| {
            let blob: Vec<u8> = r.get(1)?;
            Ok((r.get::<_, String>(0)?, quant::cosine(query, &blob)))
        },
    )?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

/// Live entries (most recently updated first) that have no vector from `embedder_id` at
/// `dim`: `(id, text to embed)`.
pub(crate) fn missing(
    conn: &Connection,
    embedder_id: &str,
    dim: usize,
    limit: usize,
) -> Result<Vec<(String, String)>, MemoryError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let sql = format!(
        "SELECT e.id, e.title, e.text FROM memory_entries e \
         LEFT JOIN memory_embeddings m \
           ON m.entry_id = e.id AND m.embedder_id = ?1 AND m.dim = ?2 \
         WHERE m.entry_id IS NULL AND {LIVE} \
         ORDER BY e.updated_ms DESC, e.id DESC LIMIT ?3"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(params![embedder_id, dim as i64, limit as i64], |r| {
        let (title, text): (String, String) = (r.get(1)?, r.get(2)?);
        Ok((r.get::<_, String>(0)?, embed_text(&title, &text)))
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

/// Normalized notes fit in full; keep this identical to the comparison in `insert`.
pub(crate) fn embed_text(title: &str, text: &str) -> String {
    crate::text::truncate_chars(&format!("{title}\n{text}"), crate::embed::MAX_EMBED_CHARS)
}
