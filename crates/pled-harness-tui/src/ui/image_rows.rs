//! The user band's images (spec §6, mockup `mockMain` rows 2-13): every image
//! of a message is a chip ` ▣ Image #1 ` with `  1280×720 · png · 214 KB`
//! after it, then the picture below, inside the band; the band's bottom row
//! closes it. The message text above drops the `@path` the paste put there.
//!
//! The picture rows are placeholder cells (`pled_harness_image::kitty`): U+10EEEE
//! with the row and column diacritics, the image id in the foreground colour.
//! On a kitty terminal they are the image. For every other protocol the frame's
//! image pass (`ui::graphics`) finds them in the buffer and draws the pixels
//! there: sixel or iTerm2, or half blocks. So the layout never depends on the
//! protocol or on a decode — the grid comes from the image's pixel size — and
//! the rows scroll, clip and cache like any text.

use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

use pled_harness_image::kitty::{self, MAX_PLACEHOLDER_CELLS};
use pled_harness_render::RenderOptions;
use pled_harness_types::ImageRef;

use super::cells::{BAND_PREFIX_W, band_row, user_band};
use crate::state::image_cache::{ImageCellCache, ImageKey, ImageSettings, ImageSrc};

#[cfg(test)]
#[path = "image_rows_tests.rs"]
pub(crate) mod image_rows_tests;

/// The user's message when an `Images` row follows it: the band without its
/// bottom row (the images close it), the attached images' `@path`s left out
/// unless `[ui] image_show_path`.
pub fn user_message(
    text: &str,
    attached: &[ImageRef],
    opts: &RenderOptions,
    settings: &ImageSettings,
) -> Vec<Line<'static>> {
    user_band(&band_text(text, attached, settings.show_path), true, opts)
}

/// `text` without the `@<path>` of every image in `images` (the TUI writes one
/// per pasted image), one neighbouring space going with each so the words
/// around it stay single-spaced.
pub fn band_text(text: &str, images: &[ImageRef], show_path: bool) -> String {
    if show_path {
        return text.to_string();
    }
    let mut out = text.to_string();
    for name in images.iter().filter_map(|image| image.name.as_deref()) {
        if name.is_empty() {
            continue;
        }
        let token = format!("@{name}");
        while let Some(start) = out.find(&token) {
            let mut start = start;
            let mut end = start + token.len();
            if out[end..].starts_with(' ') {
                end += 1;
            } else if out[..start].ends_with(' ') {
                start -= 1;
            }
            out.replace_range(start..end, "");
        }
    }
    out.trim().to_string()
}

/// The rows of an `Images` item: chip and picture per image, then the band's
/// bottom row and a blank line. Without a cache (and with pictures off) every
/// image is its chip alone. A chip without its size asks the cache once; the
/// event loop reads it from the stored file's metadata (no decode).
pub fn render_images(
    images: &[ImageRef],
    width: u16,
    opts: &RenderOptions,
    mut cache: Option<&mut ImageCellCache>,
) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for (index, image) in images.iter().enumerate() {
        let src = ImageSrc::Stored(image.hash.clone());
        let size = cache.as_deref().and_then(|cache| cache.size_of(&src));
        out.push(band_row(chip(index + 1, image, size, opts), opts));
        let Some(cache) = cache.as_deref_mut() else {
            continue;
        };
        if size.is_none() {
            cache.want_size(&src);
        }
        let Some((cols, rows)) = picture_grid(image, width, &cache.settings, opts) else {
            continue;
        };
        let key = ImageKey { src, cols, rows };
        let id = cache.placement_id(&key);
        out.extend(
            marker_spans(id, cols, rows)
                .into_iter()
                .map(|span| band_row(vec![span], opts)),
        );
    }
    out.push(band_row(Vec::new(), opts));
    out.push(Line::default());
    out
}

/// The cells a picture takes in a band `width` wide: `None` when pictures are
/// off, the terminal is ASCII-only or the image's pixel size is unknown.
fn picture_grid(
    image: &ImageRef,
    width: u16,
    settings: &ImageSettings,
    opts: &RenderOptions,
) -> Option<(u16, u16)> {
    if !settings.pictures() || opts.glyphs.ascii {
        return None;
    }
    let (w, h) = (image.width?, image.height?);
    let max_cols = settings
        .max_cols
        .min(width.saturating_sub(BAND_PREFIX_W))
        .min(MAX_PLACEHOLDER_CELLS);
    let max_rows = settings.max_rows.min(MAX_PLACEHOLDER_CELLS);
    let (cols, rows) = pled_harness_image::fit_cells(w, h, settings.cell, max_cols, max_rows);
    (cols > 0 && rows > 0).then_some((cols, rows))
}

/// ` ▣ Image #N ` in cyan on the selection colour, then the meta dim.
fn chip(
    number: usize,
    image: &ImageRef,
    size: Option<u64>,
    opts: &RenderOptions,
) -> Vec<Span<'static>> {
    let label = if opts.glyphs.ascii {
        format!(" Image #{number} ")
    } else {
        format!(" \u{25a3} Image #{number} ")
    };
    vec![
        Span::styled(label, opts.theme.cyan.patch(opts.theme.selected_bg)),
        Span::styled(format!("  {}", meta(image, size, opts)), opts.theme.dim),
    ]
}

/// `1280×720 · png · 214 KB`; parts that are not known are left out.
fn meta(image: &ImageRef, size: Option<u64>, opts: &RenderOptions) -> String {
    let times = if opts.glyphs.ascii { "x" } else { "\u{d7}" };
    let mut parts = Vec::with_capacity(3);
    if let (Some(w), Some(h)) = (image.width, image.height) {
        parts.push(format!("{w}{times}{h}"));
    }
    let format = image.mime.rsplit('/').next().unwrap_or_default();
    if !format.is_empty() {
        parts.push(format.to_string());
    }
    if let Some(size) = size {
        parts.push(pled_harness_types::format_bytes(
            usize::try_from(size).unwrap_or(usize::MAX),
        ));
    }
    parts.join(opts.glyphs.dot_sep)
}

/// One span per picture row: `cols` placeholder cells naming row and column,
/// the image id in the foreground colour.
pub fn marker_spans(id: u32, cols: u16, rows: u16) -> Vec<Span<'static>> {
    let (r, g, b) = kitty::id_rgb(id);
    let style = Style::default().fg(Color::Rgb(r, g, b));
    (0..rows)
        .map(|row| {
            let mut cells = String::with_capacity(usize::from(cols) * 10);
            for col in 0..cols {
                kitty::push_placeholder(&mut cells, row, col);
            }
            Span::styled(cells, style)
        })
        .collect()
}
