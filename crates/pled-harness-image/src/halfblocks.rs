//! Half-block cells (`▀`): the top pixel as the foreground, the bottom pixel as
//! the background, two pixel rows per terminal row.

#[cfg(test)]
#[path = "halfblocks_tests.rs"]
mod halfblocks_tests;

/// One terminal cell in a half-block picture: top pixel and bottom pixel RGB colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PreviewCell {
    pub top: (u8, u8, u8),
    pub bottom: (u8, u8, u8),
}

/// `img` scaled to exactly `cols` x `rows` cells (outer vector is rows). The
/// grid comes from [`crate::placement::fit_cells`], which already kept the
/// aspect, so every protocol fills the same cells. Empty for an empty grid.
pub fn halfblocks_exact(img: &image::DynamicImage, cols: u16, rows: u16) -> Vec<Vec<PreviewCell>> {
    if cols == 0 || rows == 0 || img.width() == 0 || img.height() == 0 {
        return Vec::new();
    }
    let (w, h) = (u32::from(cols), u32::from(rows) * 2);
    let rgba = img
        .resize_exact(w, h, image::imageops::FilterType::Triangle)
        .to_rgba8();
    (0..rows)
        .map(|row| {
            let top = u32::from(row) * 2;
            (0..w)
                .map(|x| PreviewCell {
                    top: blend_rgba(rgba.get_pixel(x, top)),
                    bottom: blend_rgba(rgba.get_pixel(x, top + 1)),
                })
                .collect()
        })
        .collect()
}

/// Alpha blend RGBA pixel over black background into RGB.
fn blend_rgba(p: &image::Rgba<u8>) -> (u8, u8, u8) {
    let a = p[3] as u32;
    let r = (p[0] as u32 * a / 255) as u8;
    let g = (p[1] as u32 * a / 255) as u8;
    let b = (p[2] as u32 * a / 255) as u8;
    (r, g, b)
}
