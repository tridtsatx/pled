use super::*;

fn png(w: u32, h: u32) -> Vec<u8> {
    let img =
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(w, h, image::Rgb([9, 99, 199])));
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

#[test]
fn the_cells_fill_the_grid() {
    let out = render_inline(&png(800, 400), 40, 10).unwrap();
    assert_eq!((out.cols, out.rows), (40, 10));
    assert!(out.cells.iter().all(|r| r.len() == 40));
}

#[test]
fn undecodable_bytes_error() {
    assert!(render_inline(b"nope", 10, 10).is_err());
}

#[test]
fn cell_colours_come_from_the_image() {
    let out = render_inline(&png(10, 10), 10, 5).unwrap();
    assert_eq!(out.cells[0][0].top, (9, 99, 199));
    assert!(out.approx_bytes() > 0);
}
