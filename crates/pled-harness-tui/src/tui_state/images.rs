//! Images in the client state.
//!
//! * The paste strip (spec §1): the prompt holds `[Image N]` tokens; on submit
//!   they are rewritten to `@<path>` text refs and resolved into `ImageSource`s
//!   for the daemon. The strip's thumbnails are placeholder cells like the
//!   transcript's pictures; their ids and half-block cells live in the strip's
//!   own [`ImageCellCache`] (bounded like every other).
//! * The settings a frame draws images with ([`AppState::image_settings`]).
//! * How a transcript pairs a user message with the `Images` row the daemon
//!   writes right after it (seq + 1), and which images are the newest.

use pled_harness_i18n::t;
use pled_harness_image::GraphicsProtocol;
use pled_harness_types::{ImageSource, TranscriptKind};

pub use pled_harness_app::state::transcript::attached_images;

use crate::clipboard_read::PastedImages;
use crate::state::AppState;
use crate::state::image_cache::{ImageCellCache, ImageSettings, ImageSrc};
use crate::state::transcript::{CellKind, Transcript};

#[cfg(test)]
#[path = "images_tests.rs"]
mod images_tests;

/// Width of one thumbnail slot in terminal columns.
pub const THUMB_SLOT_W: u16 = 20;
/// Rows a single strip of thumbnails occupies.
pub const STRIP_ROWS: u16 = 6;
/// Spec cap: the strip never exceeds 8 rows.
pub const STRIP_MAX_ROWS: u16 = 8;

/// The paste strip's image ids and half-block thumbnails (keyed by file).
#[derive(Debug, Default)]
pub struct ImageStripState {
    pub cells: ImageCellCache,
}

/// Rewrite every `[Image N]` token backed by a record into `@<path>` and
/// collect the matching `ImageSource`s, deduplicated, in order of first
/// appearance. Tokens with no matching record stay literal text.
pub fn resolve_image_tokens(images: &PastedImages, text: &str) -> (String, Vec<ImageSource>) {
    const TOKEN_PREFIX: &str = "[Image ";
    let mut out = String::with_capacity(text.len());
    let mut sources: Vec<ImageSource> = Vec::new();
    let mut seen: Vec<usize> = Vec::new();
    let mut rest = text;
    while let Some(pos) = rest.find(TOKEN_PREFIX) {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + TOKEN_PREFIX.len()..];
        // Byte length of the leading ASCII-digit run in `after`.
        let digits = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let record = if digits > 0 && after[digits..].starts_with(']') {
            after[..digits]
                .parse::<usize>()
                .ok()
                .and_then(|n| images.records().iter().find(|r| r.token == n))
        } else {
            None
        };
        match record {
            Some(rec) => {
                out.push_str(&format!("@{}", rec.path.display()));
                if !seen.contains(&rec.token) {
                    seen.push(rec.token);
                    sources.push(ImageSource::Path(rec.path.clone()));
                }
                rest = &after[digits + 1..];
            }
            None => {
                // Not a token (or no such record): copy the prefix literally and
                // keep scanning — the digits and `]` remain ordinary text.
                out.push_str(TOKEN_PREFIX);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    (out, sources)
}

/// Whether `[ui] images` asks for a protocol whose escapes a multiplexer
/// does not pass (kitty placeholders would print as missing-glyph boxes,
/// iTerm2 images not at all). Sixel is left to the multiplexer: tmux 3.4+
/// draws it itself.
fn blocked_by_multiplexer(asked: Option<GraphicsProtocol>, multiplexer: bool) -> bool {
    multiplexer
        && matches!(
            asked,
            Some(GraphicsProtocol::Kitty | GraphicsProtocol::Iterm2)
        )
}

/// A chip's file size came back: keep it and drop the lines of every
/// `Images` row showing that image, so the next frame draws the size.
pub fn image_size_ready(transcript: &mut Transcript, src: &ImageSrc, size: Option<u64>) {
    transcript.render.images.set_size(src, size);
    let (Some(hash), Some(_)) = (src.hash(), size) else {
        return;
    };
    for cell in &transcript.cells {
        if let CellKind::Item(TranscriptKind::Images { images }) = &cell.kind
            && images.iter().any(|image| image.hash == hash)
        {
            transcript.render.cache.invalidate_cell(cell.id);
            transcript.extents.remove(cell.id);
        }
    }
}

impl AppState {
    pub fn cleanup_pasted_images(&mut self) {
        let text = self.input.text.clone();
        self.pasted_images.cleanup_unreferenced(&text);
    }

    /// Records whose `[Image N]` token is still referenced by the current
    /// input. Submitted records are excluded: they stay on disk for the
    /// daemon but the preview strip no longer shows them.
    pub fn live_pasted_images(&self) -> Vec<&crate::clipboard_read::PastedImageRecord> {
        self.pasted_images
            .records()
            .iter()
            .filter(|r| !r.submitted && self.input.text.contains(r.token_label().as_str()))
            .collect()
    }

    /// Preview strip height in terminal rows: 0 when thumbnails or pictures
    /// are off, or no live `[Image N]` token remains in the input.
    pub fn image_strip_rows(&self) -> u16 {
        if self.config.ui.image_thumbnails
            && self.image_settings().pictures()
            && !self.live_pasted_images().is_empty()
        {
            STRIP_ROWS.min(STRIP_MAX_ROWS)
        } else {
            0
        }
    }

    /// What this frame draws images with: `[ui] image*`, the protocol detected
    /// at start (overridden by `[ui] images`), the cell size. An ASCII-only
    /// terminal draws chips only.
    pub fn image_settings(&self) -> ImageSettings {
        let ui = &self.config.ui;
        let protocol = if self.render_context.glyphs.ascii {
            None
        } else {
            let asked = GraphicsProtocol::from_setting(&ui.images, self.graphics.detected);
            if blocked_by_multiplexer(asked, self.graphics.multiplexer) {
                Some(GraphicsProtocol::HalfBlocks)
            } else {
                asked
            }
        };
        ImageSettings {
            protocol,
            halfblocks: ui.image_halfblocks,
            cell: self.graphics.cell,
            max_cols: ui.image_max_width.max(1),
            max_rows: ui.image_max_height.max(1),
            live: ui.images_live,
            show_path: ui.image_show_path,
            truecolor: self.truecolor,
        }
    }

    /// Say once per process that `[ui] images` asked for a protocol the
    /// multiplexer does not pass, so pictures are half blocks. Called at start
    /// and when `ui.images` changes.
    pub fn note_image_downgrade(&mut self, now: std::time::Instant) {
        if self.graphics.downgrade_noted {
            return;
        }
        let asked = GraphicsProtocol::from_setting(&self.config.ui.images, self.graphics.detected);
        if !blocked_by_multiplexer(asked, self.graphics.multiplexer) {
            return;
        }
        self.graphics.downgrade_noted = true;
        let name = asked.map_or("", GraphicsProtocol::as_str);
        self.push_toast(
            pled_harness_types::ToastLevel::Warn,
            t!("tui-toast-images-downgraded-title", protocol = name),
            Some(t!("tui-toast-images-downgraded-detail")),
            now,
        );
    }
}
