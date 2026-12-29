//! Zero-idle GPUI widget primitives and diff viewer for Pled Harness.

pub mod activity;
pub mod autoscroll;
pub mod button;
pub mod card;
pub mod chip;
pub mod code_block;
pub mod diff;
mod diff_inline;
pub mod diff_model;
mod diff_render;
pub mod effort_slider;
mod error_html;
pub mod error_text;
pub mod key_label;
pub mod log_view;
pub mod path_label;
pub mod popover;
pub mod progress_bar;
pub mod scrollbar;
mod scrollbar_math;
pub mod segmented;
pub mod spoiler;
pub mod switch;
pub mod text_input;
pub mod tooltip;

pub use button::{Button, ButtonSize, ButtonVariant, IconButton};
pub use card::Card;
pub use chip::{Chip, ChipTone, Kbd, KbdGroup};
pub use code_block::CodeBlock;
pub use diff::{Diff, DiffMode};
pub use diff_model::{
    DiffBlock, DiffDocument, DiffHunk, DiffHunkLine, DiffRow, DiffRowKind, DiffStats, SplitPair,
};
pub use effort_slider::{EffortLevel, EffortSlider};
pub use error_text::{
    ERROR_DETAILS_MAX_BYTES, ERROR_SUMMARY_MAX_CHARS, ErrorKind, ErrorText, FormattedError,
    format_error_text,
};
pub use path_label::path_label;
pub use popover::{
    Popover, PopoverAlign, PopoverPlacement, PopoverPlacementConfig, PopoverSide,
    compute_popover_placement,
};
pub use scrollbar::{ScrollAxes, Scrollable, Scrollbar, ThumbGeometry};
pub use segmented::{SegmentedControl, SegmentedOption};
pub use spoiler::{Spoiler, spoiler_cloud, spoiler_frame_driver, spoiler_seed, spoiler_width_px};
pub use switch::Switch;
pub use text_input::{TextInput, TextInputHost, TextInputStyle};
pub use tooltip::Tooltip;
