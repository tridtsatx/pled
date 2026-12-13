use std::io::Cursor;

use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use pled_harness_types::ImageRef;

use super::*;

fn png(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(w, h, Rgba(color)));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png)
        .expect("encode png");
    out.into_inner()
}

fn image_ref(name: Option<&str>, size: Option<(u32, u32)>) -> ImageRef {
    ImageRef {
        hash: "ab".repeat(32),
        mime: "image/png".into(),
        width: size.map(|s| s.0),
        height: size.map(|s| s.1),
        name: name.map(str::to_owned),
    }
}

#[test]
fn thumb_size_keeps_the_height_and_follows_the_aspect_within_caps() {
    assert_eq!(thumb_size(Some(439), Some(283)), (137, THUMB_H));
    assert_eq!(thumb_size(Some(100), Some(100)), (THUMB_H, THUMB_H));
    // A tall screenshot and a panorama hit the caps instead of squeezing or stretching.
    assert_eq!(thumb_size(Some(706), Some(1568)), (THUMB_MIN_W, THUMB_H));
    assert_eq!(thumb_size(Some(1568), Some(100)), (THUMB_MAX_W, THUMB_H));
    // Unknown or zero sizes give a square placeholder instead of dividing by zero.
    assert_eq!(thumb_size(None, Some(10)), (THUMB_H, THUMB_H));
    assert_eq!(thumb_size(Some(0), Some(0)), (THUMB_H, THUMB_H));
}

#[test]
fn cover_crop_is_the_centred_rect_of_the_box_aspect() {
    // Wider than the 2:1 box: the sides go.
    assert_eq!(cover_crop(400, 100, 100, 100), (150, 0, 100, 100));
    // Taller: top and bottom go.
    assert_eq!(cover_crop(100, 400, 100, 100), (0, 150, 100, 100));
    // Same aspect: nothing is cut.
    assert_eq!(cover_crop(200, 100, 40, 20), (0, 0, 200, 100));
    // Degenerate input is returned whole.
    assert_eq!(cover_crop(0, 5, 10, 10), (0, 0, 0, 5));
}

#[test]
fn fit_within_only_shrinks() {
    assert_eq!(fit_within(1000, 500, 2048), (1000, 500));
    assert_eq!(fit_within(4000, 1000, 2000), (2000, 500));
    assert_eq!(fit_within(1, 5000, 2000), (1, 2000));
}

#[test]
fn decode_thumb_is_downscaled_cropped_and_bgra() {
    let (tw, th) = thumb_size(Some(706), Some(1568));
    let decoded = decode_thumb(&png(706, 1568, [10, 20, 30, 255]), tw, th).expect("decodes");
    // At most two texture pixels per box pixel, never the full-size picture.
    assert!(decoded.width <= tw * 2 && decoded.height <= th * 2);
    assert_eq!(
        decoded.bgra.len(),
        (decoded.width * decoded.height * 4) as usize
    );
    // RGBA (10, 20, 30, 255) is stored as BGRA.
    assert_eq!(&decoded.bgra[..4], &[30, 20, 10, 255]);
    assert!(decoded.into_render_image().is_some());
}

#[test]
fn decode_thumb_keeps_a_small_picture_as_it_is() {
    let decoded = decode_thumb(&png(30, 20, [0, 0, 0, 255]), 60, 40).expect("decodes");
    assert_eq!((decoded.width, decoded.height), (30, 20));
}

#[test]
fn undecodable_bytes_give_none() {
    assert!(decode_thumb(b"not an image", 88, 88).is_none());
    assert!(decode_full(b"", 2048).is_none());
}

#[test]
fn remote_lightbox_decodes_only_bounded_previews() {
    use base64::prelude::*;
    use pled_harness_image::prepare::{MAX_LONG_SIDE, MAX_PREPARED_BYTES};

    let preview = BASE64_STANDARD.encode(png(2, 1, [1, 2, 3, 255]));
    let decoded = decode_remote(&preview).expect("preview");
    assert_eq!(&decoded.bgra[..4], &[3, 2, 1, 255]);
    assert!(decode_remote("not base64").is_none());
    let too_wide = BASE64_STANDARD.encode(png(MAX_LONG_SIDE + 1, 1, [0; 4]));
    assert!(decode_remote(&too_wide).is_none());
    let mut large = png(1, 1, [0; 4]);
    large.resize(MAX_PREPARED_BYTES + 1, 0);
    assert!(decode_remote(&BASE64_STANDARD.encode(large)).is_none());
}

#[test]
fn decode_full_downscales_to_the_edge() {
    let decoded = decode_full(&png(300, 100, [1, 2, 3, 255]), 150).expect("decodes");
    assert_eq!((decoded.width, decoded.height), (150, 50));
}

#[test]
fn labels_fall_back_to_the_position_and_show_the_size() {
    let named = image_ref(Some("shot.png"), Some((439, 283)));
    assert_eq!(chip_label(&named, 0), "shot.png (439×283)");
    assert_eq!(
        chip_label(&image_ref(None, Some((1, 2))), 1),
        "image 2 (1×2)"
    );
    assert_eq!(chip_label(&image_ref(None, None), 2), "image 3");
    assert_eq!(
        tooltip_label(&named, 0, Some(2048)),
        "shot.png · 439×283 · 2.0 KB"
    );
    assert_eq!(tooltip_label(&image_ref(None, None), 0, None), "image 1");
}

#[test]
fn lru_evicts_the_least_recently_used_by_count() {
    let mut lru = Lru::new(2, usize::MAX);
    assert!(lru.insert("a".into(), 1, 0).is_empty());
    assert!(lru.insert("b".into(), 2, 0).is_empty());
    assert_eq!(lru.get("a"), Some(&1)); // a is now newer than b
    assert_eq!(lru.insert("c".into(), 3, 0), vec![2]);
    assert_eq!(lru.len(), 2);
    assert_eq!(lru.get("b"), None);
}

#[test]
fn lru_evicts_by_bytes_but_keeps_the_newest_entry() {
    let mut lru = Lru::new(100, 10);
    lru.insert("a".into(), "a", 6);
    assert_eq!(lru.insert("b".into(), "b", 6), vec!["a"]);
    assert_eq!(lru.bytes(), 6);
    // One entry over the byte cap on its own stays: the caller just asked for it.
    assert!(lru.insert("big".into(), "big", 50).contains(&"b"));
    assert_eq!(lru.len(), 1);
    assert_eq!(lru.bytes(), 50);
}

#[test]
fn lru_replacing_a_key_returns_the_old_value_and_fixes_the_bytes() {
    let mut lru = Lru::new(10, 100);
    lru.insert("a".into(), 1, 30);
    assert_eq!(lru.insert("a".into(), 2, 10), vec![1]);
    assert_eq!(lru.bytes(), 10);
    assert_eq!(lru.drain(), vec![2]);
    assert_eq!((lru.len(), lru.bytes()), (0, 0));
}
