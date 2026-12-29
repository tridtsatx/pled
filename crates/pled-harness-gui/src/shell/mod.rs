//! Desktop workspace shell: root view, responsive docking chrome (topbar, sidebar,
//! activity rail), keymap actions/gestures, and overlay/view coordination.

pub(crate) mod cli_dialog;
pub(crate) mod context_popover;
mod context_snapshot;
pub(crate) mod effort_popover;
pub(crate) mod eviction_dialog;
pub mod keymap;
pub mod layout;
pub(crate) mod message_jump;
pub(crate) mod message_jump_logic;
pub mod overlays;
pub mod rail;
pub(crate) mod rail_cards;
pub mod rail_detail;
pub(crate) mod rail_file;
pub mod rail_find;
pub(crate) mod rail_output;
mod rail_resize;
pub(crate) mod rail_task_diff;
pub(crate) mod rail_task_meter;
mod rail_webview;
pub(crate) mod report_dialog;
pub(crate) mod reset_panel;
pub(crate) mod reset_popover_block;
pub mod root;
mod root_actions;
mod root_cli;
mod root_events;
mod root_folders;
mod root_host;
mod root_keys;
mod root_ladybug;
mod root_rail_file;
mod root_remote;
mod root_render;
mod root_report;
mod root_session_menu;
mod root_setup;
pub mod session_logic;
pub(crate) mod session_menu;
pub(crate) mod session_menu_logic;
mod session_nav;
pub(crate) mod settings_pane;
pub(crate) mod setup_passphrase_dialog;
pub mod sidebar;
mod sidebar_groups;
mod sidebar_rows;
pub(crate) mod sidebar_select;
pub(crate) mod sidekick_card;
pub mod toasts;
pub mod topbar;
mod usage_meters;
pub(crate) mod voice_menu;

#[cfg(test)]
#[path = "shell_tests.rs"]
mod shell_tests;

pub use keymap::{
    CycleEffort, CycleMode, DOUBLE_ESC_WINDOW_MS, DOUBLE_SHIFT_WINDOW_MS, DoubleEscDetector,
    DoubleShiftDetector, EscapeOutcome, KeymapProfile, NewSession, OpenContextView, OpenFolder,
    OpenModelPicker, OpenPalette, OpenSessions, OpenSettings, OpenShortcuts, Quit,
    SHELL_KEY_CONTEXT, StopOrEscape, ToggleLastTool, ToggleRail, ToggleSidebar, active_profile,
    default_shortcuts, register_keybindings, shortcuts,
};
pub use layout::{
    ActiveDrawer, ActiveView, BRANCH_CHIP_PX, BREADCRUMB_PROJECT_PX, CENTER_MIN_W_PX, DockLayout,
    METER_COMPACT_PX, RAIL_DEFAULT_W_PX, RAIL_MAX_W_PX, RAIL_MIN_W_PX, RAIL_SPLIT_PX,
    RailCardVisibility, RailDetail, SIDEBAR_DOCK_PX, clamp_rail_width,
};
pub use overlays::{ActiveOverlay, MAX_PALETTE_FILES, build_palette_items, build_session_entries};
pub use rail_detail::TaskLogFilter;
pub use root::Shell;
pub use session_logic::{
    FocusReturnStack, NewSessionAction, decide_new_session_action, is_session_meta_empty,
    resolve_live_session_meta,
};
pub use topbar::{format_meter_summary, format_tokens};

/// Shared zero-argument GPUI UI callback.
pub type UiCallback = std::rc::Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>;
/// Shared single-argument GPUI UI callback.
pub type UiArgCallback<T> = std::rc::Rc<dyn Fn(T, &mut gpui::Window, &mut gpui::App)>;
/// Shared two-argument GPUI UI callback.
pub type UiArg2Callback<A, B> = std::rc::Rc<dyn Fn(A, B, &mut gpui::Window, &mut gpui::App)>;
