//! From image bytes to what a terminal draws in an image's cells.
//!
//! An image is decoded once and scaled to its cell box ([`BoxImage`]); every
//! payload is cut from that box: a sixel or iTerm2 image of the cell rows that
//! are visible (an image scrolled partly out of view is cropped, never swapped
//! for text), or the whole box as a kitty transmit. Pure: no terminal IO, no
//! caching — the TUI owns both.

use std::ops::Range;

use image::{DynamicImage, ImageEncoder, RgbaImage};

use crate::detect::GraphicsProtocol;
use crate::placement::{CellPx, box_px, crop_rows_px};

#[cfg(test)]
#[path = "graphic_tests.rs"]
mod graphic_tests;

/// Largest image file read for display: 16 MiB.
pub const MAX_FILE_SIZE: u64 = 16 * 1024 * 1024;
/// Largest image width decoded for display.
pub const MAX_IMAGE_WIDTH: u32 = 8000;
/// Largest image height decoded for display.
pub const MAX_IMAGE_HEIGHT: u32 = 8000;
/// Largest cell box in pixels (32 MB of RGBA). A box never exceeds its source
/// ([`crate::placement::fit_cells`] does not scale up); this guards absurd cell
/// sizes or grids handed in from elsewhere.
pub const MAX_BOX_PIXELS: u64 = 8_000_000;

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("file size {size} exceeds maximum {limit} bytes")]
    FileSizeExceeded { size: u64, limit: u64 },

    #[error("image dimensions {width}x{height} exceed limit {max_width}x{max_height}")]
    DimensionsExceeded {
        width: u32,
        height: u32,
        max_width: u32,
        max_height: u32,
    },

    #[error("cell box {width}x{height} px is empty or over the {MAX_BOX_PIXELS} pixel limit")]
    BadBox { width: u32, height: u32 },

    #[error("{0} has no pixel payload")]
    NotGraphics(&'static str),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("image decode error: {0}")]
    Image(#[from] image::ImageError),

    #[error("sixel encode error: {0}")]
    Sixel(String),
}

/// Read an image file, refusing one over [`MAX_FILE_SIZE`] before reading it.
pub fn read_capped(path: &std::path::Path) -> Result<Vec<u8>, ImageError> {
    let size = std::fs::metadata(path)?.len();
    if size > MAX_FILE_SIZE {
        return Err(ImageError::FileSizeExceeded {
            size,
            limit: MAX_FILE_SIZE,
        });
    }
    Ok(std::fs::read(path)?)
}

/// Pixel size from the header only (nothing is decoded).
pub fn image_size(bytes: &[u8]) -> Result<(u32, u32), ImageError> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    Ok(reader.into_dimensions()?)
}

/// PNG of raw RGBA pixels (a clipboard bitmap); an error when `rgba` is not
/// exactly `width * height * 4` bytes. The caller bounds the pixel count.
pub fn rgba_to_png(width: u32, height: u32, rgba: Vec<u8>) -> Result<Vec<u8>, ImageError> {
    let img = RgbaImage::from_raw(width, height, rgba).ok_or_else(|| {
        image::ImageError::Parameter(image::error::ParameterError::from_kind(
            image::error::ParameterErrorKind::DimensionMismatch,
        ))
    })?;
    png(&img)
}

/// Decode `bytes`, refusing images over [`MAX_IMAGE_WIDTH`] x
/// [`MAX_IMAGE_HEIGHT`] before allocating the pixels.
pub fn decode_checked(bytes: &[u8]) -> Result<DynamicImage, ImageError> {
    let (width, height) = image_size(bytes)?;
    if width > MAX_IMAGE_WIDTH || height > MAX_IMAGE_HEIGHT {
        return Err(ImageError::DimensionsExceeded {
            width,
            height,
            max_width: MAX_IMAGE_WIDTH,
            max_height: MAX_IMAGE_HEIGHT,
        });
    }
    Ok(image::load_from_memory(bytes)?)
}

/// An image scaled to exactly its `cols` x `rows` cell box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoxImage {
    pub cols: u16,
    pub rows: u16,
    pub cell: CellPx,
    pub rgba: RgbaImage,
}

impl BoxImage {
    /// Decode `bytes` and scale them to the box.
    pub fn decode(bytes: &[u8], cols: u16, rows: u16, cell: CellPx) -> Result<Self, ImageError> {
        Self::from_image(&decode_checked(bytes)?, cols, rows, cell)
    }

    pub fn from_image(
        img: &DynamicImage,
        cols: u16,
        rows: u16,
        cell: CellPx,
    ) -> Result<Self, ImageError> {
        let (width, height) = box_px(cols, rows, cell);
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_BOX_PIXELS {
            return Err(ImageError::BadBox { width, height });
        }
        let rgba = img
            .resize_exact(width, height, image::imageops::FilterType::Triangle)
            .to_rgba8();
        Ok(Self {
            cols,
            rows,
            cell,
            rgba,
        })
    }

    /// Heap size, for cache accounting.
    pub fn approx_bytes(&self) -> usize {
        self.rgba.as_raw().len()
    }

    /// The pixels of cell rows `rows` (clamped to the box); `None` when that
    /// leaves nothing to draw.
    fn crop(&self, rows: Range<u16>, sixel: bool) -> Option<RgbaImage> {
        let rows = rows.start.min(self.rows)..rows.end.min(self.rows);
        let (top, height) = crop_rows_px(rows, self.cell, sixel);
        if height == 0 {
            return None;
        }
        Some(image::imageops::crop_imm(&self.rgba, 0, top, self.rgba.width(), height).to_image())
    }
}

/// The payload that draws cell rows `rows` of `image` with `proto`: a sixel or
/// iTerm2 image of just those rows, or (kitty) the whole box transmitted as
/// image `id` — kitty crops by itself.
pub fn encode(
    proto: GraphicsProtocol,
    image: &BoxImage,
    rows: Range<u16>,
    id: u32,
) -> Result<String, ImageError> {
    match proto {
        GraphicsProtocol::Sixel => {
            let crop = image.crop(rows, true).ok_or(ImageError::BadBox {
                width: 0,
                height: 0,
            })?;
            crate::sixel::encode_sixel_rgba(crop.as_raw(), crop.width(), crop.height())
                .map_err(|e| ImageError::Sixel(e.to_string()))
        }
        GraphicsProtocol::Iterm2 => {
            let visible = rows.end.min(image.rows).saturating_sub(rows.start);
            let crop = image.crop(rows, false).ok_or(ImageError::BadBox {
                width: 0,
                height: 0,
            })?;
            Ok(crate::iterm2::encode_iterm2(
                &png(&crop)?,
                image.cols,
                visible,
            ))
        }
        GraphicsProtocol::Kitty => Ok(crate::kitty::transmit(
            id,
            &png(&image.rgba)?,
            image.cols,
            image.rows,
        )),
        GraphicsProtocol::HalfBlocks => Err(ImageError::NotGraphics("half blocks")),
    }
}

/// Fast PNG: the payload is shown once, compression only has to be cheap.
fn png(rgba: &RgbaImage) -> Result<Vec<u8>, ImageError> {
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(
        &mut out,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Adaptive,
    )
    .write_image(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(out)
}
