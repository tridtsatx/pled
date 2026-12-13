//! Ratatui/terminal render caches plugged into `pled_harness_app`'s generic state types.

use std::collections::{HashSet, VecDeque};

use pled_harness_app::state::transcript::{Cell, ToolStreams, TranscriptRender};
use pled_harness_render::{LineCache, RenderCacheKey, RenderOptions};

use super::image_cache::{ImageCellCache, ImageSettings};

/// Pre-rendered ratatui lines for a git/file diff, cached by width and render epoch.
pub type TuiRenderedDiff = (RenderCacheKey, Vec<ratatui::text::Line<'static>>);

pub(crate) struct RenderProfile {
    pub(crate) width: u16,
    pub(crate) options: RenderOptions,
    pub(crate) anim_frame: u64,
}

/// Terminal-specific caches stored inside `Transcript<TuiTranscriptRender>`.
pub struct TuiTranscriptRender {
    pub cache: LineCache,
    /// Decoded inline images (32 entries / 4 MB, LRU); see `tui_state::image_cache`.
    pub images: ImageCellCache,
    render_profile: Option<RenderProfile>,
}

impl Default for TuiTranscriptRender {
    fn default() -> Self {
        Self {
            cache: LineCache::new(20_000),
            images: ImageCellCache::default(),
            render_profile: None,
        }
    }
}

impl TuiTranscriptRender {
    pub(crate) fn set_render_profile(
        &mut self,
        width: u16,
        options: &RenderOptions,
        anim_frame: u64,
    ) {
        self.render_profile = Some(RenderProfile {
            width,
            options: options.clone(),
            anim_frame,
        });
    }

    /// Take the frame's image settings. A change the rendered lines depend on
    /// (or an image id map that started over) drops the cached lines.
    pub fn set_images(&mut self, settings: ImageSettings) {
        let ids_reset = self.images.take_ids_reset();
        if ids_reset || self.images.settings.line_key() != settings.line_key() {
            self.cache.clear();
        }
        self.images.settings = settings;
    }
}

impl TranscriptRender for TuiTranscriptRender {
    fn clear(&mut self) {
        self.cache.clear();
        self.images.clear();
        self.render_profile = None;
    }

    fn invalidate_cell(&mut self, cell_id: u64) {
        self.cache.invalidate_cell(cell_id);
    }

    fn thinking(&self) -> bool {
        self.render_profile
            .as_ref()
            .is_some_and(|profile| profile.options.thinking)
    }

    fn measure_prepend(
        &mut self,
        cells: &VecDeque<Cell>,
        prefix: usize,
        expanded: &HashSet<u64>,
        tool_streams: &ToolStreams,
    ) -> usize {
        self.render_profile.as_ref().map_or(0, |profile| {
            crate::ui::dialog::measure_cell_lines(
                cells,
                prefix,
                expanded,
                &mut self.cache,
                &mut self.images,
                tool_streams,
                profile,
            )
        })
    }
}
