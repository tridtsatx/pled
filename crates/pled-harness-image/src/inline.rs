//! Half-block rendering of an inline image at its cell grid: the fallback (and
//! the interim picture while a graphics payload is being encoded) that every
//! terminal can show.

use crate::graphic::{ImageError, decode_checked};
use crate::halfblocks::{PreviewCell, halfblocks_exact};

#[cfg(test)]
#[path = "inline_tests.rs"]
mod inline_tests;

/// A rendered inline image: `cells.len() == rows`, every row `cols` cells wide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineImage {
    pub cols: u16,
    pub rows: u16,
    pub cells: Vec<Vec<PreviewCell>>,
}

impl InlineImage {
    /// Approximate heap size, for cache accounting.
    pub fn approx_bytes(&self) -> usize {
        self.cols as usize * self.rows as usize * std::mem::size_of::<PreviewCell>()
    }
}

/// Decode `bytes` and render them as exactly `cols` x `rows` half-block cells.
pub fn render_inline(bytes: &[u8], cols: u16, rows: u16) -> Result<InlineImage, ImageError> {
    let img = decode_checked(bytes)?;
    let cells = halfblocks_exact(&img, cols, rows);
    let rows = cells.len() as u16;
    let cols = cells.first().map(|r| r.len() as u16).unwrap_or(0);
    Ok(InlineImage { cols, rows, cells })
}
