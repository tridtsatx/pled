//! Transcript: the session timeline (messages, thinking, tool calls, events).

mod autoscroll;
pub mod cells;
mod cells_extra;
pub mod diff;
mod file_links;
pub(crate) mod link_strip;
pub mod model;
mod model_tools;
pub mod navigate;
mod reveal;
pub(crate) mod shot_size;
pub mod thinking;
mod thumb_cache;
mod thumbs;
mod thumbs_render;
pub mod tools;
pub mod view;
mod view_files;
mod view_find_bar;
mod view_images;
mod view_render;
mod view_tool_extras;
pub mod web_previews;

#[cfg(test)]
#[path = "model_tests.rs"]
mod model_tests;

pub use diff::{TimelinePatch, ToolToggleTarget, diff_timeline, last_toggleable_tool_target};
pub use model::{
    TimelineBuildInput, TimelineEntry, TimelineEntryKind, TimelineKey, build_timeline,
};
pub use view::{TranscriptView, TranscriptViewEvent};
