use super::*;

const CELL: CellPx = CellPx { w: 10, h: 20 };

#[test]
fn a_screenshot_fills_the_height_cap_and_keeps_its_aspect() {
    // 1280x720 into 100x20 cells of 10x20 px: 400 px tall wins, 711 px wide.
    assert_eq!(fit_cells(1280, 720, CELL, 100, 20), (71, 20));
}

#[test]
fn a_wide_image_is_bounded_by_the_width_cap() {
    // 4000x500: 1000 px wide wins, 125 px tall -> 6 rows.
    assert_eq!(fit_cells(4000, 500, CELL, 100, 20), (100, 6));
}

#[test]
fn a_small_image_is_never_scaled_up() {
    assert_eq!(fit_cells(64, 64, CELL, 100, 20), (6, 3));
}

#[test]
fn tiny_and_empty_images() {
    assert_eq!(fit_cells(1, 1, CELL, 100, 20), (1, 1));
    assert_eq!(fit_cells(0, 10, CELL, 100, 20), (0, 0));
    assert_eq!(fit_cells(10, 10, CELL, 0, 20), (0, 0));
}

#[test]
fn the_box_is_the_grid_in_pixels() {
    assert_eq!(box_px(71, 20, CELL), (710, 400));
}

#[test]
fn a_crop_maps_cell_rows_to_pixel_rows() {
    assert_eq!(crop_rows_px(0..20, CELL, false), (0, 400));
    assert_eq!(crop_rows_px(5..8, CELL, false), (100, 60));
    // Sixel: 3 rows of 20 px = 60 px is already six-aligned; 1 row is cut to 18.
    assert_eq!(crop_rows_px(5..8, CELL, true), (100, 60));
    assert_eq!(crop_rows_px(5..6, CELL, true), (100, 18));
    let odd = CellPx { w: 9, h: 19 };
    assert_eq!(crop_rows_px(0..2, odd, true), (0, 36));
    assert_eq!(crop_rows_px(3..3, CELL, true), (60, 0));
}

#[test]
fn cell_size_comes_from_the_window_or_the_fallback() {
    assert_eq!(
        CellPx::from_window(1920, 1080, 192, 54),
        CellPx { w: 10, h: 20 }
    );
    assert_eq!(CellPx::from_window(0, 0, 192, 54), CellPx::FALLBACK);
    assert_eq!(CellPx::from_window(1920, 1080, 0, 54), CellPx::FALLBACK);
    // A pixel size smaller than the cell count is not a real reading.
    assert_eq!(CellPx::from_window(100, 50, 192, 54), CellPx::FALLBACK);
}
