//! Terminal- and ratatui-specific state kept in `pled-harness-tui` rather than
//! `pled-harness-app`: focus/overlay stack, mouse selection, vim input mode,
//! terminal inline-image caches and graphics state, ratatui render context,
//! and the `TranscriptRender` implementation.

pub mod focus;
pub mod graphics;
pub mod image_cache;
pub mod images;
pub mod lru;
pub mod render;
pub mod selection;
pub mod transcript_render;
pub mod vim;

#[cfg(test)]
mod tui_integration_tests;

pub use focus::{Focus, Overlay, ThemePickerStep};
pub use render::RenderContext;
pub use selection::Selection;
pub(crate) use transcript_render::RenderProfile;
pub use transcript_render::{TuiRenderedDiff, TuiTranscriptRender};
pub use vim::{VimEffect, VimMode, VimState};
