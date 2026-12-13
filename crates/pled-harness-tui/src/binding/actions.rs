//! Rebindable actions, scopes, descriptions and stable resolution order.

use pled_harness_i18n::t;

use super::{Binding, Keymap};

/// All rebindable actions in pled-harness-tui.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    FollowAgent,
    FilesOverlay,
    NextAgent,
    PrevAgent,
    SessionPicker,
    BgList,
    ScrollUp,
    ScrollDown,
    ScrollTop,
    ScrollBottom,
    Cancel,
    Submit,
    Newline,
    ClearInput,
    DeleteWordForward,
    DeleteWordBack,
    StopAgent,
    KillTask,
    CycleMode,
    CopySelection,
    SelectAgent1,
    SelectAgent2,
    SelectAgent3,
    SelectAgent4,
    SelectAgent5,
    SelectAgent6,
    SelectAgent7,
    SelectAgent8,
    SelectAgent9,
    SelectSession1,
    SelectSession2,
    SelectSession3,
    SelectSession4,
    SelectSession5,
    SelectSession6,
    SelectSession7,
    SelectSession8,
    SelectSession9,
    SubmitNow,
    RemoveQueued,
    ClearQueue,
    PasteImage,
    /// Paste from the system clipboard: an image when one is there, otherwise text.
    PasteClipboard,
    /// Open the plan/agents overlay, which is where the rail lives below 80 columns.
    RailOverlay,
    /// Toggle zero-data-retention for the session (only `zdr = "session"`).
    ToggleZdr,
    /// Hold the notifications bound for the orchestrator, then release them
    /// paced instead of in one burst.
    ToggleLock,
    /// Open the search (its empty query lists the hub) — the `ctrl+,` half of
    /// the entry (§4.2); double-Shift is the other.
    Menu,
    /// Open the help menu — the `?` key on an empty prompt.
    Help,
    /// Open the model picker. `alt+m` (the mockup's chord) already backs
    /// `cycle_mode` for terminals without a shifted Tab, so it is `alt+p`.
    ModelPicker,
    /// Toggle `favorite` on the model picker's selected row (§9.1).
    ModelPickerFavorite,
    /// Toggle `zdr_capable` on the model picker's selected row (§9.1).
    ModelPickerZdr,
    /// Force-refresh the model catalog, bypassing the stale cache (§9.1).
    ModelPickerRefresh,
    /// Step the model palette's capability filter (all / reasoning / vision).
    ModelPickerKind,
    /// Switch the highlighted provider to its next stored account.
    ModelPickerAccount,
    /// Sign the highlighted provider's active account out.
    ModelPickerLogout,
    /// Make the highlighted model the one that summarizes the context
    /// (`context.compaction_model`); again on the same model clears it.
    ModelPickerCompaction,
    /// Expand or collapse the newest tool-call cell with hidden output (§6);
    /// a click on a cell does the same for that specific cell.
    ExpandOutput,
    /// Move the prompt cursor one word left (readline `backward-word`).
    MoveWordLeft,
    /// Move the prompt cursor one word right (readline `forward-word`).
    MoveWordRight,
    /// Move the prompt cursor to the very start of the input.
    MoveStart,
    /// Move the prompt cursor to the very end of the input.
    MoveEnd,
    /// Delete the current logical (`\n`-delimited) line of the prompt.
    DeleteLine,
    /// Search the prompt and `!` history (readline `reverse-search-history`).
    HistorySearch,
}

/// The part of the UI a rebindable action applies to — the Keys menu groups
/// its rows by it (§5.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Works anywhere in the app.
    Global,
    /// The prompt input — including the keys gated on an empty prompt.
    Prompt,
    /// Inside the centred menus. The base's own keys (§3.4) are not
    /// rebindable, so no `Action` carries this scope yet.
    Menu,
    /// The agents/sessions rail.
    Rail,
    /// The bottom panel — agent transcript and task output.
    Panel,
    /// The pickers (the model palette, theme…): their keys resolve only
    /// while the picker overlay owns the keyboard, so a chord spelled like
    /// a global one (`alt+f`) is not a conflict (§9.1).
    Picker,
}

impl Scope {
    /// Display order for the Keys menu's section headers.
    pub const ALL: [Scope; 6] = [
        Self::Global,
        Self::Prompt,
        Self::Menu,
        Self::Rail,
        Self::Panel,
        Self::Picker,
    ];

    /// The section label — rendered `[global]`-style by the menu.
    pub fn label(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Prompt => "prompt",
            Self::Menu => "menu",
            Self::Rail => "rail",
            Self::Panel => "panel",
            Self::Picker => "picker",
        }
    }

    /// Keys for this scope resolve through the shared `action_for` ladder in
    /// `handle_key` (Normal/Panel focus) — everything but the overlay-local
    /// scopes, whose keys live behind the overlay routing and never reach it.
    fn on_global_ladder(self) -> bool {
        matches!(self, Self::Global | Self::Prompt | Self::Rail | Self::Panel)
    }

    /// Whether two actions can compete for the same chord: identical scopes
    /// always race, and any two scopes on the shared ladder shadow each
    /// other regardless of their post-resolution gating. A picker chord and
    /// a global chord spelled alike never meet — exactly one context is
    /// live at a time.
    pub fn overlaps(self, other: Scope) -> bool {
        self == other || (self.on_global_ladder() && other.on_global_ladder())
    }
}

impl Action {
    /// Stable snake_case TOML name for config serialization.
    pub fn name(self) -> &'static str {
        match self {
            Self::FollowAgent => "follow_agent",
            Self::FilesOverlay => "files_overlay",
            Self::NextAgent => "next_agent",
            Self::PrevAgent => "prev_agent",
            Self::SessionPicker => "session_picker",
            Self::BgList => "bg_list",
            Self::ScrollUp => "scroll_up",
            Self::ScrollDown => "scroll_down",
            Self::ScrollTop => "scroll_top",
            Self::ScrollBottom => "scroll_bottom",
            Self::Cancel => "cancel",
            Self::Submit => "submit",
            Self::Newline => "newline",
            Self::ClearInput => "clear_input",
            Self::DeleteWordForward => "delete_word_forward",
            Self::DeleteWordBack => "delete_word_back",
            Self::StopAgent => "stop_agent",
            Self::KillTask => "kill_task",
            Self::CycleMode => "cycle_mode",
            Self::CopySelection => "copy_selection",
            Self::SelectAgent1 => "select_agent_1",
            Self::SelectAgent2 => "select_agent_2",
            Self::SelectAgent3 => "select_agent_3",
            Self::SelectAgent4 => "select_agent_4",
            Self::SelectAgent5 => "select_agent_5",
            Self::SelectAgent6 => "select_agent_6",
            Self::SelectAgent7 => "select_agent_7",
            Self::SelectAgent8 => "select_agent_8",
            Self::SelectAgent9 => "select_agent_9",
            Self::SelectSession1 => "select_session_1",
            Self::SelectSession2 => "select_session_2",
            Self::SelectSession3 => "select_session_3",
            Self::SelectSession4 => "select_session_4",
            Self::SelectSession5 => "select_session_5",
            Self::SelectSession6 => "select_session_6",
            Self::SelectSession7 => "select_session_7",
            Self::SelectSession8 => "select_session_8",
            Self::SelectSession9 => "select_session_9",
            Self::SubmitNow => "submit_now",
            Self::RemoveQueued => "remove_queued",
            Self::ClearQueue => "clear_queue",
            Self::PasteImage => "paste_image",
            Self::PasteClipboard => "paste_clipboard",
            Self::RailOverlay => "rail_overlay",
            Self::ToggleZdr => "toggle_zdr",
            Self::ToggleLock => "toggle_lock",
            Self::Menu => "menu",
            Self::Help => "help",
            Self::ModelPicker => "model_picker",
            Self::ModelPickerFavorite => "model_picker_favorite",
            Self::ModelPickerZdr => "model_picker_zdr",
            Self::ModelPickerRefresh => "model_picker_refresh",
            Self::ModelPickerKind => "model_picker_kind",
            Self::ModelPickerAccount => "model_picker_account",
            Self::ModelPickerLogout => "model_picker_logout",
            Self::ModelPickerCompaction => "model_picker_compaction",
            Self::ExpandOutput => "expand_output",
            Self::MoveWordLeft => "move_word_left",
            Self::MoveWordRight => "move_word_right",
            Self::MoveStart => "move_start",
            Self::MoveEnd => "move_end",
            Self::DeleteLine => "delete_line",
            Self::HistorySearch => "history_search",
        }
    }

    /// User-friendly description shown in the keybindings overlay.
    pub fn description(self) -> String {
        match self {
            Self::FollowAgent => t!("tui-key-follow-agent"),
            Self::FilesOverlay => t!("tui-key-files-overlay"),
            Self::NextAgent => t!("tui-key-next-agent"),
            Self::PrevAgent => t!("tui-key-prev-agent"),
            Self::SessionPicker => t!("tui-key-session-picker"),
            Self::BgList => t!("tui-key-bg-list"),
            Self::ScrollUp => t!("tui-key-scroll-up"),
            Self::ScrollDown => t!("tui-key-scroll-down"),
            Self::ScrollTop => t!("tui-key-scroll-top"),
            Self::ScrollBottom => t!("tui-key-scroll-bottom"),
            Self::Cancel => t!("tui-key-cancel"),
            Self::Submit => t!("tui-key-submit"),
            Self::Newline => t!("tui-key-newline"),
            Self::ClearInput => t!("tui-key-clear-input"),
            Self::DeleteWordForward => t!("tui-key-delete-word-forward"),
            Self::DeleteWordBack => t!("tui-key-delete-word-back"),
            Self::StopAgent => t!("tui-key-stop-agent"),
            Self::KillTask => t!("tui-key-kill-task"),
            Self::CycleMode => t!("tui-key-cycle-mode"),
            Self::CopySelection => t!("tui-key-copy-selection"),
            Self::SelectAgent1 => t!("tui-key-select-agent-main"),
            Self::SelectAgent2 => t!("tui-key-select-agent-n", n = 2),
            Self::SelectAgent3 => t!("tui-key-select-agent-n", n = 3),
            Self::SelectAgent4 => t!("tui-key-select-agent-n", n = 4),
            Self::SelectAgent5 => t!("tui-key-select-agent-n", n = 5),
            Self::SelectAgent6 => t!("tui-key-select-agent-n", n = 6),
            Self::SelectAgent7 => t!("tui-key-select-agent-n", n = 7),
            Self::SelectAgent8 => t!("tui-key-select-agent-n", n = 8),
            Self::SelectAgent9 => t!("tui-key-select-agent-n", n = 9),
            Self::SelectSession1 => t!("tui-key-select-session-n", n = 1),
            Self::SelectSession2 => t!("tui-key-select-session-n", n = 2),
            Self::SelectSession3 => t!("tui-key-select-session-n", n = 3),
            Self::SelectSession4 => t!("tui-key-select-session-n", n = 4),
            Self::SelectSession5 => t!("tui-key-select-session-n", n = 5),
            Self::SelectSession6 => t!("tui-key-select-session-n", n = 6),
            Self::SelectSession7 => t!("tui-key-select-session-n", n = 7),
            Self::SelectSession8 => t!("tui-key-select-session-n", n = 8),
            Self::SelectSession9 => t!("tui-key-select-session-n", n = 9),
            Self::SubmitNow => t!("tui-key-submit-now"),
            Self::RemoveQueued => t!("tui-key-remove-queued"),
            Self::ClearQueue => t!("tui-key-clear-queue"),
            Self::PasteImage => t!("tui-key-paste-image"),
            Self::PasteClipboard => t!("tui-key-paste-clipboard"),
            Self::RailOverlay => t!("tui-key-rail-overlay"),
            Self::ToggleZdr => t!("tui-key-toggle-zdr"),
            Self::ToggleLock => t!("tui-key-toggle-lock"),
            Self::Menu => t!("tui-key-menu"),
            Self::Help => t!("tui-key-help"),
            Self::ModelPicker => t!("tui-key-model-picker"),
            Self::ModelPickerFavorite => t!("tui-key-model-picker-favorite"),
            Self::ModelPickerZdr => t!("tui-key-model-picker-zdr"),
            Self::ModelPickerRefresh => t!("tui-key-model-picker-refresh"),
            Self::ModelPickerKind => t!("tui-key-model-picker-kind"),
            Self::ModelPickerAccount => t!("tui-key-model-picker-account"),
            Self::ModelPickerLogout => t!("tui-key-model-picker-logout"),
            Self::ModelPickerCompaction => t!("tui-key-model-picker-compaction"),
            Self::ExpandOutput => t!("tui-key-expand-output"),
            Self::MoveWordLeft => t!("tui-key-move-word-left"),
            Self::MoveWordRight => t!("tui-key-move-word-right"),
            Self::MoveStart => t!("tui-key-move-start"),
            Self::MoveEnd => t!("tui-key-move-end"),
            Self::DeleteLine => t!("tui-key-delete-line"),
            Self::HistorySearch => t!("tui-key-history-search"),
        }
    }

    /// Where the action applies — the section the Keys menu files it under
    /// (§5.4). Keys gated on an empty prompt (`?`, `.`) count as `Prompt`;
    /// `s`/`k` act only on an open panel, so they are `Panel`.
    pub fn scope(self) -> Scope {
        match self {
            Self::Menu
            | Self::Cancel
            | Self::SessionPicker
            | Self::FilesOverlay
            | Self::RailOverlay
            | Self::ToggleZdr
            | Self::CycleMode
            | Self::ToggleLock
            | Self::ModelPicker
            | Self::ScrollUp
            | Self::ScrollDown
            | Self::ScrollTop
            | Self::ScrollBottom
            | Self::CopySelection
            | Self::ExpandOutput => Scope::Global,
            Self::Submit
            | Self::Newline
            | Self::SubmitNow
            | Self::ClearInput
            | Self::DeleteWordForward
            | Self::DeleteWordBack
            | Self::MoveWordLeft
            | Self::MoveWordRight
            | Self::MoveStart
            | Self::MoveEnd
            | Self::DeleteLine
            | Self::HistorySearch
            | Self::RemoveQueued
            | Self::ClearQueue
            | Self::PasteImage
            | Self::PasteClipboard
            | Self::Help
            | Self::BgList => Scope::Prompt,
            Self::FollowAgent
            | Self::NextAgent
            | Self::PrevAgent
            | Self::SelectAgent1
            | Self::SelectAgent2
            | Self::SelectAgent3
            | Self::SelectAgent4
            | Self::SelectAgent5
            | Self::SelectAgent6
            | Self::SelectAgent7
            | Self::SelectAgent8
            | Self::SelectAgent9
            | Self::SelectSession1
            | Self::SelectSession2
            | Self::SelectSession3
            | Self::SelectSession4
            | Self::SelectSession5
            | Self::SelectSession6
            | Self::SelectSession7
            | Self::SelectSession8
            | Self::SelectSession9 => Scope::Rail,
            Self::StopAgent | Self::KillTask => Scope::Panel,
            Self::ModelPickerFavorite
            | Self::ModelPickerZdr
            | Self::ModelPickerRefresh
            | Self::ModelPickerKind
            | Self::ModelPickerAccount
            | Self::ModelPickerLogout
            | Self::ModelPickerCompaction => Scope::Picker,
        }
    }

    /// The factory bindings — what [`Keymap::defaults`] installs, what
    /// `ctrl+r` restores and what the Keys menu's `default` line shows. The
    /// default keymap is built once; this borrows from it.
    pub fn default(self) -> &'static [Binding] {
        static DEFAULTS: std::sync::OnceLock<Keymap> = std::sync::OnceLock::new();
        DEFAULTS.get_or_init(Keymap::defaults).bindings_for(self)
    }
}

pub const ACTION_NAMES: &[(&str, Action)] = &[
    ("follow_agent", Action::FollowAgent),
    ("files_overlay", Action::FilesOverlay),
    ("next_agent", Action::NextAgent),
    ("prev_agent", Action::PrevAgent),
    ("session_picker", Action::SessionPicker),
    ("bg_list", Action::BgList),
    ("scroll_up", Action::ScrollUp),
    ("scroll_down", Action::ScrollDown),
    ("scroll_top", Action::ScrollTop),
    ("scroll_bottom", Action::ScrollBottom),
    ("cancel", Action::Cancel),
    ("submit", Action::Submit),
    ("newline", Action::Newline),
    ("clear_input", Action::ClearInput),
    ("delete_word_forward", Action::DeleteWordForward),
    ("delete_word_back", Action::DeleteWordBack),
    ("stop_agent", Action::StopAgent),
    ("kill_task", Action::KillTask),
    ("cycle_mode", Action::CycleMode),
    ("copy_selection", Action::CopySelection),
    ("select_agent_1", Action::SelectAgent1),
    ("select_agent_2", Action::SelectAgent2),
    ("select_agent_3", Action::SelectAgent3),
    ("select_agent_4", Action::SelectAgent4),
    ("select_agent_5", Action::SelectAgent5),
    ("select_agent_6", Action::SelectAgent6),
    ("select_agent_7", Action::SelectAgent7),
    ("select_agent_8", Action::SelectAgent8),
    ("select_agent_9", Action::SelectAgent9),
    ("select_session_1", Action::SelectSession1),
    ("select_session_2", Action::SelectSession2),
    ("select_session_3", Action::SelectSession3),
    ("select_session_4", Action::SelectSession4),
    ("select_session_5", Action::SelectSession5),
    ("select_session_6", Action::SelectSession6),
    ("select_session_7", Action::SelectSession7),
    ("select_session_8", Action::SelectSession8),
    ("select_session_9", Action::SelectSession9),
    ("submit_now", Action::SubmitNow),
    ("remove_queued", Action::RemoveQueued),
    ("clear_queue", Action::ClearQueue),
    ("paste_image", Action::PasteImage),
    ("paste_clipboard", Action::PasteClipboard),
    ("rail_overlay", Action::RailOverlay),
    ("toggle_zdr", Action::ToggleZdr),
    ("toggle_lock", Action::ToggleLock),
    ("menu", Action::Menu),
    ("help", Action::Help),
    ("model_picker", Action::ModelPicker),
    ("expand_output", Action::ExpandOutput),
    ("move_word_left", Action::MoveWordLeft),
    ("move_word_right", Action::MoveWordRight),
    ("move_start", Action::MoveStart),
    ("move_end", Action::MoveEnd),
    ("delete_line", Action::DeleteLine),
    ("history_search", Action::HistorySearch),
    // Overlay-scoped actions sit last: `action_for` returns the first match,
    // and a chord spelled like a global one (`alt+f`, `alt+z`) must keep
    // resolving to its global owner in Normal focus (§9.1).
    ("model_picker_favorite", Action::ModelPickerFavorite),
    ("model_picker_zdr", Action::ModelPickerZdr),
    ("model_picker_refresh", Action::ModelPickerRefresh),
    ("model_picker_kind", Action::ModelPickerKind),
    ("model_picker_account", Action::ModelPickerAccount),
    ("model_picker_logout", Action::ModelPickerLogout),
    ("model_picker_compaction", Action::ModelPickerCompaction),
];
