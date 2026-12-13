//! Reciprocal rank fusion: `score(d) = sum over ranked lists of 1 / (K + rank(d))`, with
//! ranks starting at 1. Only ranks matter, so BM25 relevances and cosine similarities (which
//! live on unrelated scales) combine without any normalisation or tuned weights.

use std::collections::HashMap;

/// The constant from the original RRF paper; larger flattens the head of each list.
pub const RRF_K: f64 = 60.0;

/// Fuse best-first lists of ids. Returns `(id, score)` best first; ties break by id so the
/// order is deterministic.
pub fn fuse<'a>(lists: &[&[&'a str]]) -> Vec<(&'a str, f64)> {
    let mut score: HashMap<&'a str, f64> = HashMap::new();
    for list in lists {
        for (i, id) in list.iter().enumerate() {
            *score.entry(*id).or_insert(0.0) += 1.0 / (RRF_K + (i + 1) as f64);
        }
    }
    let mut out: Vec<(&'a str, f64)> = score.into_iter().collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    out
}
