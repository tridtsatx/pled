//! Cutting a byte stream into transport messages.

use crate::noise::MAX_STREAM_CHUNK;

/// `data` in pieces of at most [`MAX_STREAM_CHUNK`] bytes.
pub fn chunks(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    data.chunks(MAX_STREAM_CHUNK)
}

/// `text` cut to at most `max` bytes on a character boundary.
pub fn truncate_utf8(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
#[path = "chunk_tests.rs"]
mod chunk_tests;
