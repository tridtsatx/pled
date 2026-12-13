use std::io::Write as _;

use super::*;

const CELL: CellPx = CellPx { w: 10, h: 20 };

/// 40x80 px: the top half red, the bottom half blue.
fn two_band_png() -> Vec<u8> {
    let mut img = image::RgbaImage::new(40, 80);
    for (_, y, p) in img.enumerate_pixels_mut() {
        *p = if y < 40 {
            image::Rgba([255, 0, 0, 255])
        } else {
            image::Rgba([0, 0, 255, 255])
        };
    }
    let mut out = Vec::new();
    DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

/// Box of 4x4 cells = 40x80 px, the same as the source.
fn band_box() -> BoxImage {
    BoxImage::decode(&two_band_png(), 4, 4, CELL).unwrap()
}

fn decode_sixel(esc: &str) -> icy_sixel::SixelImage {
    icy_sixel::SixelImage::decode(esc.as_bytes()).expect("valid sixel")
}

#[test]
fn the_box_is_the_cell_grid_in_pixels() {
    let img = band_box();
    assert_eq!((img.rgba.width(), img.rgba.height()), (40, 80));
    assert_eq!(img.approx_bytes(), 40 * 80 * 4);
}

#[test]
fn a_sixel_of_all_rows_is_the_whole_box() {
    let esc = encode(GraphicsProtocol::Sixel, &band_box(), 0..4, 0).unwrap();
    assert!(esc.starts_with("\x1bP") && esc.ends_with("\x1b\\"));
    let out = decode_sixel(&esc);
    // 80 px is not a multiple of 6: cut to 78 so no band spills into a fifth row.
    assert_eq!((out.width, out.height), (40, 78));
}

#[test]
fn a_sixel_crop_holds_only_the_visible_rows() {
    // Rows 2..4 are the bottom (blue) half.
    let out = decode_sixel(&encode(GraphicsProtocol::Sixel, &band_box(), 2..4, 0).unwrap());
    assert_eq!((out.width, out.height), (40, 36));
    assert!(
        out.pixels
            .chunks(4)
            .all(|p| p[2] > 200 && p[0] < 50 && p[3] == 255),
        "only blue pixels in the bottom crop"
    );
    // Row 0 alone is red.
    let top = decode_sixel(&encode(GraphicsProtocol::Sixel, &band_box(), 0..1, 0).unwrap());
    assert_eq!((top.width, top.height), (40, 18));
    assert!(top.pixels.chunks(4).all(|p| p[0] > 200 && p[2] < 50));
}

#[test]
fn a_crop_past_the_box_is_clamped_and_an_empty_one_errors() {
    let out = decode_sixel(&encode(GraphicsProtocol::Sixel, &band_box(), 3..9, 0).unwrap());
    assert_eq!(out.height, 18);
    assert!(encode(GraphicsProtocol::Sixel, &band_box(), 4..9, 0).is_err());
    assert!(encode(GraphicsProtocol::HalfBlocks, &band_box(), 0..4, 0).is_err());
}

#[test]
fn an_iterm2_crop_is_sized_in_cells() {
    let esc = encode(GraphicsProtocol::Iterm2, &band_box(), 1..3, 0).unwrap();
    assert!(esc.starts_with("\x1b]1337;File=inline=1;width=4;height=2;preserveAspectRatio=1:"));
    assert!(esc.ends_with('\x07'));
    let b64 = esc.rsplit_once(':').unwrap().1.trim_end_matches('\x07');
    use base64::Engine as _;
    let png = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .unwrap();
    assert_eq!(image_size(&png).unwrap(), (40, 40));
}

#[test]
fn a_kitty_payload_transmits_the_whole_box_once() {
    let esc = encode(GraphicsProtocol::Kitty, &band_box(), 2..3, 77).unwrap();
    assert!(esc.starts_with("\x1b_Ga=T,U=1,f=100,t=d,q=2,i=77,c=4,r=4,"));
}

#[test]
fn a_box_is_bounded() {
    let img = decode_checked(&two_band_png()).unwrap();
    assert!(matches!(
        BoxImage::from_image(&img, 0, 4, CELL),
        Err(ImageError::BadBox { .. })
    ));
    assert!(matches!(
        BoxImage::from_image(&img, 1000, 1000, CELL),
        Err(ImageError::BadBox { .. })
    ));
}

#[test]
fn an_oversized_file_is_refused_before_reading() {
    let file = tempfile::NamedTempFile::new().unwrap();
    file.as_file().set_len(MAX_FILE_SIZE + 1).unwrap();
    match read_capped(file.path()) {
        Err(ImageError::FileSizeExceeded { size, limit }) => {
            assert_eq!((size, limit), (MAX_FILE_SIZE + 1, MAX_FILE_SIZE));
        }
        other => panic!("expected FileSizeExceeded, got {other:?}"),
    }
    let mut small = tempfile::NamedTempFile::new().unwrap();
    small.write_all(b"abc").unwrap();
    assert_eq!(read_capped(small.path()).unwrap(), b"abc");
}

#[test]
fn oversized_dimensions_are_refused_before_decoding() {
    let mut bytes = Vec::new();
    DynamicImage::ImageRgb8(image::RgbImage::new(8001, 1))
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
    assert!(matches!(
        decode_checked(&bytes),
        Err(ImageError::DimensionsExceeded { width: 8001, .. })
    ));
}

#[test]
fn rgba_to_png_round_trips_and_rejects_a_short_buffer() {
    let bytes = rgba_to_png(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
    assert_eq!(image_size(&bytes).unwrap(), (2, 1));
    assert!(rgba_to_png(2, 2, vec![0; 4]).is_err());
}
