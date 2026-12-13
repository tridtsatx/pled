use super::*;

#[test]
fn the_grid_is_exactly_the_requested_cells() {
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::new(100, 50));
    let grid = halfblocks_exact(&img, 40, 10);
    assert_eq!(grid.len(), 10);
    assert!(grid.iter().all(|row| row.len() == 40));
}

#[test]
fn an_empty_grid_or_image_draws_nothing() {
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::new(10, 10));
    assert!(halfblocks_exact(&img, 0, 5).is_empty());
    assert!(halfblocks_exact(&img, 5, 0).is_empty());
    let empty = image::DynamicImage::ImageRgb8(image::RgbImage::new(0, 0));
    assert!(halfblocks_exact(&empty, 5, 5).is_empty());
}

#[test]
fn top_and_bottom_pixels_become_foreground_and_background() {
    // Top-left red, top-right green, bottom-left blue, bottom-right white.
    let mut img = image::RgbaImage::new(2, 2);
    img.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
    img.put_pixel(1, 0, image::Rgba([0, 255, 0, 255]));
    img.put_pixel(0, 1, image::Rgba([0, 0, 255, 255]));
    img.put_pixel(1, 1, image::Rgba([255, 255, 255, 255]));
    let grid = halfblocks_exact(&image::DynamicImage::ImageRgba8(img), 2, 1);
    assert_eq!(grid[0][0].top, (255, 0, 0));
    assert_eq!(grid[0][0].bottom, (0, 0, 255));
    assert_eq!(grid[0][1].top, (0, 255, 0));
    assert_eq!(grid[0][1].bottom, (255, 255, 255));
}

#[test]
fn transparency_blends_over_black() {
    let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([200, 100, 50, 0]));
    let grid = halfblocks_exact(&image::DynamicImage::ImageRgba8(img), 2, 1);
    assert_eq!(grid[0][0].top, (0, 0, 0));
}
