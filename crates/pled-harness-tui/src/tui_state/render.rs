//! The render context the draw path reads: theme, colour mode, glyphs, the
//! render options handed to `pled-harness-render`, and the runtime-config hook that
//! rebuilds them.

use pled_harness_render::{ColorMode, Glyphs, RenderOptions};
use pled_harness_types::config::ShimmerMode;

use crate::state::AppState;

#[cfg(test)]
#[path = "render_tests.rs"]
mod render_tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderContext {
    pub theme: pled_harness_render::Theme,
    pub glyphs: Glyphs,
    pub color: ColorMode,
    pub thinking: bool,
    pub expand_hint: String,
    /// [`pled_harness_i18n::generation`] the cached rows were drawn under: a language switch
    /// changes it, which drops the caches like a theme change does.
    pub language: u64,
}

/// The glyph table for this config: ASCII under `ui.ascii_only`.
pub(crate) fn glyphs_for(config: &pled_harness_types::Config) -> Glyphs {
    Glyphs::new(config.ui.ascii_only)
}

pub(crate) fn expand_hint_for(keymap: &crate::binding::Keymap) -> String {
    keymap
        .hint(crate::binding::Action::ExpandOutput)
        .unwrap_or_else(|| "click".to_string())
}

impl AppState {
    pub fn render_options(&self, width: u16) -> RenderOptions {
        RenderOptions::with_theme_color(
            width,
            self.config.ui.ascii_only,
            self.theme.clone(),
            self.color_mode,
        )
        .glyphs(glyphs_for(&self.config))
        .thinking(self.config.ui.show_thinking)
        .expand_hint(expand_hint_for(&self.keymap))
        .cache_epoch(self.render_epoch)
        .shimmer(self.shimmer_mode())
        .anim(self.anim)
    }

    /// The sweep to draw, if any.
    ///
    /// A terminal with no colour cannot show a sweep, and a monochrome client
    /// should not pay for the per-character walk that produces one: the tiers
    /// collapse to a single style, so the animation would be invisible work on
    /// every frame.
    pub fn shimmer_mode(&self) -> ShimmerMode {
        if self.color_mode == ColorMode::Mono {
            ShimmerMode::Off
        } else {
            self.config.ui.shimmer
        }
    }

    pub fn sync_render_context(&mut self) {
        let next = RenderContext {
            theme: self.theme.clone(),
            glyphs: glyphs_for(&self.config),
            color: self.color_mode,
            thinking: self.config.ui.show_thinking,
            expand_hint: expand_hint_for(&self.keymap),
            language: pled_harness_i18n::generation(),
        };
        if self.render_context == next {
            return;
        }
        self.render_context = next;
        self.render_epoch = self.render_epoch.wrapping_add(1);
        let truecolor = self.truecolor;
        if let Some(header) = &mut self.transcript.header {
            header.truecolor = truecolor;
        }
        self.transcript.render.cache.clear();
        self.panel.agent_transcript.render.cache.clear();
        if let Some(diff) = &mut self.panel.diff {
            diff.rendered = None;
        }
        if let Some(diff) = &mut self.git.diff {
            diff.rendered = None;
        }
    }

    pub fn rebuild_theme(&mut self) {
        self.color_mode = ColorMode::from_setting(&self.config.ui.color, self.detected_color_mode);
        self.truecolor = self.color_mode == ColorMode::Truecolor;
        let (palette, _) = pled_harness_config::theme::load_theme(&self.paths, &self.config.theme);
        self.theme = pled_harness_render::Theme::from_palette(&palette, self.truecolor);
    }

    pub fn apply_runtime_config(&mut self, key: &str) {
        if key == "ui.color" || key.starts_with("theme.") {
            self.rebuild_theme();
        }
        if key == "ui.language" {
            pled_harness_app::language::apply(&self.paths, &self.config.ui.language);
        }
        if key == "ui.transcript_cells" {
            let max_cells = self.config.ui.transcript_cells;
            self.transcript.set_max_cells(max_cells);
            self.panel.agent_transcript.set_max_cells(max_cells);
        }
        if key == "ui.images" {
            self.note_image_downgrade(std::time::Instant::now());
        }
        self.sync_render_context();
    }
}
