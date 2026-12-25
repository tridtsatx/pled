use super::*;

#[test]
fn chunks_cover_the_data_in_order_within_the_limit() {
    let data: Vec<u8> = (0..(MAX_STREAM_CHUNK * 2 + 10))
        .map(|i| (i % 251) as u8)
        .collect();
    let parts: Vec<&[u8]> = chunks(&data).collect();
    assert_eq!(parts.len(), 3);
    assert!(parts.iter().all(|part| part.len() <= MAX_STREAM_CHUNK));
    assert_eq!(parts.concat(), data);
    assert_eq!(chunks(&[]).count(), 0);
}

#[test]
fn truncation_keeps_whole_characters() {
    assert_eq!(truncate_utf8("hello", 10), "hello");
    assert_eq!(truncate_utf8("hello", 3), "hel");
    // "é" is two bytes: a cut inside it backs up.
    assert_eq!(truncate_utf8("aé", 2), "a");
}
