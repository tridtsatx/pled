use crate::quant::{HEADER_BYTES, cosine, dequantize, dim_of, quantize};
use crate::rrf::{RRF_K, fuse};

#[test]
fn round_trip_error_is_within_half_a_step() {
    let v: Vec<f32> = (0..256)
        .map(|i| ((i as f32) * 0.37).sin() * 3.0 - 0.4)
        .collect();
    let blob = quantize(&v).unwrap();
    assert_eq!(
        blob.len(),
        HEADER_BYTES + 256,
        "one byte per dimension plus the scale"
    );
    assert_eq!(dim_of(&blob), Some(256));
    let back = dequantize(&blob).unwrap();
    let step = v.iter().fold(0.0f32, |m, x| m.max(x.abs())) / 127.0;
    for (a, b) in v.iter().zip(&back) {
        assert!(
            (a - b).abs() <= step / 2.0 + 1e-6,
            "{a} vs {b} (step {step})"
        );
    }
    // The extremes map onto the end of the byte range, never past it.
    let ext = quantize(&[-5.0, 5.0, 0.0]).unwrap();
    assert_eq!(ext[HEADER_BYTES..], [(-127i8) as u8, 127u8, 0u8]);
}

#[test]
fn quantize_rejects_unusable_vectors() {
    assert!(quantize(&[]).is_err());
    assert!(quantize(&[1.0, f32::NAN]).is_err());
    assert!(quantize(&[f32::INFINITY]).is_err());
    assert!(quantize(&vec![1.0; crate::quant::MAX_DIM + 1]).is_err());
    assert!(dequantize(&[1, 2, 3]).is_none());
    assert_eq!(cosine(&[1.0], &[1, 2, 3]), 0.0, "malformed blob");
}

#[test]
fn an_all_zero_vector_is_stored_and_matches_nothing() {
    let blob = quantize(&[0.0, 0.0, 0.0]).unwrap();
    assert_eq!(dequantize(&blob).unwrap(), vec![0.0; 3]);
    assert_eq!(cosine(&[1.0, 2.0, 3.0], &blob), 0.0);
}

#[test]
fn cosine_on_bytes_tracks_float_cosine() {
    let a = [0.9f32, 0.1, -0.3, 0.5];
    let b = [0.8f32, 0.0, -0.2, 0.6];
    let exact = crate::embed::cosine(&a, &b);
    let approx = cosine(&a, &quantize(&b).unwrap());
    assert!((exact - approx).abs() < 0.01, "{exact} vs {approx}");
    assert!((cosine(&a, &quantize(&a).unwrap()) - 1.0).abs() < 0.01);
    assert_eq!(
        cosine(&a, &quantize(&[1.0, 2.0]).unwrap()),
        0.0,
        "dimension mismatch"
    );
    assert!(cosine(&[1.0, 0.0], &quantize(&[0.0, 1.0]).unwrap()).abs() < 1e-9);
}

#[test]
fn rrf_prefers_documents_both_rankings_like() {
    // "b" is second in both lists; "a" and "c" each top exactly one.
    let lex = ["a", "b", "x"];
    let sem = ["c", "b", "y"];
    let fused = fuse(&[&lex, &sem]);
    assert_eq!(fused[0].0, "b");
    let want_b = 2.0 / (RRF_K + 2.0);
    assert!((fused[0].1 - want_b).abs() < 1e-12);
    // Single-list heads tie on score; the id breaks the tie deterministically.
    assert_eq!(fused[1].0, "a");
    assert_eq!(fused[2].0, "c");
    assert_eq!(fused.len(), 5);
    assert!(fuse(&[]).is_empty());
}
