//! The OS clipboard read through `arboard`, for the platform with no helper
//! program to shell out to (Windows: `wl-paste`/`xclip`/`pbpaste` do not exist
//! there). Unix keeps the helper-program path in `clipboard_read`; off Windows
//! these are stubs that report an empty clipboard.

/// UTF-8 text on the clipboard; `None` when there is none, or it is empty.
pub fn read_text() -> Option<String> {
    imp::read_text().filter(|text| !text.is_empty())
}

/// The clipboard bitmap as PNG bytes; `None` when there is no image, it cannot
/// be encoded, or it is over [`MAX_RGBA_BYTES`] of raw pixels.
pub fn read_png() -> Option<Vec<u8>> {
    imp::read_png()
}

/// Raw RGBA bytes read from the clipboard before encoding (an 8K screenshot is
/// ~130 MiB); larger bitmaps are skipped rather than encoded. The encoded PNG
/// is capped again by `IMAGE_PASTE_MAX_BYTES` in the paste handler.
#[cfg(any(windows, test))]
const MAX_RGBA_BYTES: usize = 256 * 1024 * 1024;

#[cfg(windows)]
mod imp {
    pub fn read_text() -> Option<String> {
        let mut clipboard = arboard::Clipboard::new().ok()?;
        clipboard.get_text().ok()
    }

    pub fn read_png() -> Option<Vec<u8>> {
        let mut clipboard = arboard::Clipboard::new().ok()?;
        let image = clipboard.get_image().ok()?;
        if image.bytes.len() > super::MAX_RGBA_BYTES {
            return None;
        }
        let width = u32::try_from(image.width).ok()?;
        let height = u32::try_from(image.height).ok()?;
        match pled_harness_image::graphic::rgba_to_png(width, height, image.bytes.into_owned()) {
            Ok(png) => Some(png),
            Err(err) => {
                log::debug!("clipboard image encode failed: {err}");
                None
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn read_text() -> Option<String> {
        None
    }

    pub fn read_png() -> Option<Vec<u8>> {
        None
    }
}

#[cfg(test)]
#[path = "clipboard_os_tests.rs"]
mod clipboard_os_tests;
