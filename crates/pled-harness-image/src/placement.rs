//! Cell geometry of an inline image: how many terminal cells it takes, the
//! pixel box those cells cover, and which pixel rows a run of visible cell rows
//! maps to when the image is scrolled partly out of view.
//!
//! Every protocol draws from the same grid: the image is scaled to exactly
//! `cols * cell.w` x `rows * cell.h` pixels, so cell row `r` always shows pixel
//! rows `r * cell.h .. (r + 1) * cell.h` and a crop lines up with the text
//! around it.

use std::ops::Range;

#[cfg(test)]
#[path = "placement_tests.rs"]
mod placement_tests;

/// Pixel size of one terminal cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellPx {
    pub w: u16,
    pub h: u16,
}

impl CellPx {
    /// Used when the terminal does not report its pixel size: most monospace
    /// cells are close to 1:2.
    pub const FALLBACK: CellPx = CellPx { w: 10, h: 20 };

    /// Cell size from the window size in pixels and in cells (`TIOCGWINSZ`);
    /// [`CellPx::FALLBACK`] when any of them is zero or the result is absurd.
    pub fn from_window(px_w: u16, px_h: u16, cols: u16, rows: u16) -> CellPx {
        if px_w == 0 || px_h == 0 || cols == 0 || rows == 0 {
            return Self::FALLBACK;
        }
        let w = px_w / cols;
        let h = px_h / rows;
        if (2..=200).contains(&w) && (4..=400).contains(&h) {
            CellPx { w, h }
        } else {
            Self::FALLBACK
        }
    }
}

/// Cells an image of `w` x `h` pixels takes: aspect kept, never scaled up past
/// its own size, at most `max_cols` x `max_rows`, at least one cell each way.
/// `(0, 0)` for an empty image or an empty box.
pub fn fit_cells(w: u32, h: u32, cell: CellPx, max_cols: u16, max_rows: u16) -> (u16, u16) {
    if w == 0 || h == 0 || max_cols == 0 || max_rows == 0 || cell.w == 0 || cell.h == 0 {
        return (0, 0);
    }
    let (cw, ch) = (f64::from(cell.w), f64::from(cell.h));
    let scale = (f64::from(max_cols) * cw / f64::from(w))
        .min(f64::from(max_rows) * ch / f64::from(h))
        .min(1.0);
    let cols = (f64::from(w) * scale / cw)
        .round()
        .clamp(1.0, f64::from(max_cols)) as u16;
    let rows = (f64::from(h) * scale / ch)
        .round()
        .clamp(1.0, f64::from(max_rows)) as u16;
    (cols, rows)
}

/// Pixel size of a `cols` x `rows` grid.
pub fn box_px(cols: u16, rows: u16, cell: CellPx) -> (u32, u32) {
    (
        u32::from(cols) * u32::from(cell.w),
        u32::from(rows) * u32::from(cell.h),
    )
}

/// The pixel rows `(top, height)` of the image box that cell rows `rows`
/// cover. For sixel the height is cut down to a multiple of six: sixel paints
/// six-pixel bands, and a partial band would spill into the next cell row.
pub fn crop_rows_px(rows: Range<u16>, cell: CellPx, sixel: bool) -> (u32, u32) {
    let top = u32::from(rows.start) * u32::from(cell.h);
    let height = u32::from(rows.end.saturating_sub(rows.start)) * u32::from(cell.h);
    if sixel && height >= 6 {
        (top, height - height % 6)
    } else {
        (top, height)
    }
}
