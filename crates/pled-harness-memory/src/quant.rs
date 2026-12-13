//! int8 vector storage: one `f32` scale followed by one signed byte per dimension.
//!
//! `scale = max|x| / 127` and `q = round(x / scale)`, so every element is within
//! `scale / 2` of its original and the byte range is never exceeded. A 256-d vector takes
//! 260 bytes instead of 1 KiB; cosine against an `f32` query is computed straight from the
//! bytes, without materialising the dequantised vector.

use crate::error::MemoryError;

/// Bytes in front of the quantised elements: the little-endian `f32` scale.
pub const HEADER_BYTES: usize = 4;
/// Largest dimension accepted (bounds one blob at ~16 KiB).
pub const MAX_DIM: usize = 16_384;

/// Quantise `v`. Rejects empty, oversized and non-finite vectors. An all-zero vector (an
/// embedder's answer for a text it has no signal for) is stored as such: it matches nothing
/// ([`cosine`] is 0) but counts as embedded, so a backfill does not retry it forever.
pub fn quantize(v: &[f32]) -> Result<Vec<u8>, MemoryError> {
    if v.is_empty() || v.len() > MAX_DIM {
        return Err(MemoryError::Embedder(format!(
            "vector dimension {} is outside 1..={MAX_DIM}",
            v.len()
        )));
    }
    if v.iter().any(|x| !x.is_finite()) {
        return Err(MemoryError::Embedder(
            "vector contains a non-finite value".to_string(),
        ));
    }
    let max = v.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    // A zero scale would divide by zero below; every element is 0 then anyway.
    let scale = if max == 0.0 { 1.0 } else { max / 127.0 };
    let mut out = Vec::with_capacity(HEADER_BYTES + v.len());
    out.extend_from_slice(&(if max == 0.0 { 0.0 } else { scale }).to_le_bytes());
    out.extend(
        v.iter()
            .map(|x| (x / scale).round().clamp(-127.0, 127.0) as i8 as u8),
    );
    Ok(out)
}

/// Dimension of a blob, or `None` when it is too short to hold a header.
pub fn dim_of(blob: &[u8]) -> Option<usize> {
    blob.len().checked_sub(HEADER_BYTES).filter(|d| *d > 0)
}

fn scale_of(blob: &[u8]) -> Option<f32> {
    let head: [u8; HEADER_BYTES] = blob.get(..HEADER_BYTES)?.try_into().ok()?;
    Some(f32::from_le_bytes(head))
}

/// Back to `f32` (tests, diagnostics). `None` for a malformed blob.
pub fn dequantize(blob: &[u8]) -> Option<Vec<f32>> {
    let scale = scale_of(blob)?;
    dim_of(blob)?;
    Some(
        blob[HEADER_BYTES..]
            .iter()
            .map(|b| f32::from(*b as i8) * scale)
            .collect(),
    )
}

/// Cosine similarity of an `f32` query and a stored vector; 0.0 for a malformed blob, a
/// dimension mismatch or a zero vector.
pub fn cosine(query: &[f32], blob: &[u8]) -> f64 {
    let Some(dim) = dim_of(blob) else {
        return 0.0;
    };
    if dim != query.len() {
        return 0.0;
    }
    let (mut dot, mut nq, mut nd) = (0.0f64, 0.0f64, 0.0f64);
    for (x, b) in query.iter().zip(&blob[HEADER_BYTES..]) {
        let (x, y) = (f64::from(*x), f64::from(*b as i8));
        dot += x * y;
        nq += x * x;
        nd += y * y;
    }
    if nq == 0.0 || nd == 0.0 {
        0.0
    } else {
        // The scale cancels in the ratio, so the header is never read here.
        dot / (nq.sqrt() * nd.sqrt())
    }
}
