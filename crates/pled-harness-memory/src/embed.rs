//! Optional semantic layer: the [`Embedder`] trait and f32 vector math. OFF by default
//! (`[memory] embedder = "off"`); `pled-harness-embed` supplies the two implementations (a
//! provider's `/embeddings` endpoint and a local static model).
//!
//! Why no external vector database: Pled Harness is a single binary, a person's memory is a
//! few hundred short notes per scope, and FTS5 (BM25 + prefix) already finds most hits.
//! A brute-force cosine scan over at most [`MAX_VECTORS`] int8 vectors (5000 x 256 ~ 1.3 MB,
//! a few ms) is simpler and cheaper than running or linking a vector index, and keeps
//! everything in the one SQLite file next to the entries.
//!
//! Recall fuses the BM25 and the vector ranking with reciprocal rank fusion (see [`crate::rrf`]);
//! entry boosts (recency, pin, recall count) multiply afterwards.

use crate::error::MemoryError;

/// Cap on vectors stored and scanned per scope; the least recently updated entries lose
/// theirs first and are re-embedded on demand.
pub const MAX_VECTORS: usize = 5000;
/// Texts per [`Embedder::embed`] call made by the store (the embedder may split further).
pub const EMBED_BATCH: usize = 32;
/// Characters of a text handed to an embedder (entries are already capped below this; the
/// query is not).
pub const MAX_EMBED_CHARS: usize = 2500;

/// Produces embeddings for texts. Called from blocking threads only (the store is
/// synchronous); implementations may block on the network. Cheap to share.
pub trait Embedder: Send + Sync {
    /// One vector per input text, in order; all of the same dimension.
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, MemoryError>;
    /// Stable id of the model (and anything that changes its output); vectors of different
    /// ids are never mixed and a change of id invalidates the stored ones.
    fn id(&self) -> &str;
}

/// Embed `texts` and check the answer: one vector each, one common non-zero dimension.
pub(crate) fn embed_checked(
    emb: &dyn Embedder,
    texts: &[String],
) -> Result<Vec<Vec<f32>>, MemoryError> {
    let out = emb.embed(texts)?;
    let dim = out.first().map_or(0, Vec::len);
    if out.len() != texts.len()
        || !(1..=crate::quant::MAX_DIM).contains(&dim)
        || out
            .iter()
            .any(|v| v.len() != dim || !v.iter().all(|x| x.is_finite()))
    {
        return Err(MemoryError::Embedder(format!(
            "embedder '{}' returned an unexpected shape ({} vectors for {} texts)",
            emb.id(),
            out.len(),
            texts.len()
        )));
    }
    Ok(out)
}

/// Cosine similarity; 0.0 for mismatched or zero vectors.
pub fn cosine(a: &[f32], b: &[f32]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let (mut dot, mut na, mut nb) = (0.0f64, 0.0f64, 0.0f64);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (f64::from(*x), f64::from(*y));
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}
