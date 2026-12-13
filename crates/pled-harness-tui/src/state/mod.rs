//! All mutable TUI state: wraps `pled_harness_app::state::ClientState` with
//! ratatui/terminal-specific UI state (focus, overlays, selection, vim mode,
//! theme, keymap, inline image caches, attention). Re-exports moved modules so
//! `crate::state::*` paths keep working across the TUI.

pub use pled_harness_app::state::{
    activity, files, history_store, input, pasted_text, questions, rail, session_list, slots,
    stats, wait,
};

pub use crate::tui_state::{graphics, image_cache, images, selection, vim};

pub mod transcript {
    pub use pled_harness_app::state::transcript::{
        BackgroundKind, BackgroundOutcome, BackgroundResult, Cell, CellKind, GroupHead, HeaderInfo,
        HeaderPlace, MAX_TOOL_STREAM_CHARS, MAX_TOOL_STREAMS, MAX_TRANSCRIPT_BYTES, MascotKind,
        PermExplain, Segment, StableRevision, ToolStreamView, ToolStreams, TranscriptRender,
        attached_images, cell_extent, day_index, explain_level_name, group,
    };

    pub(crate) use crate::tui_state::RenderProfile;

    pub type Transcript =
        pled_harness_app::state::transcript::Transcript<crate::tui_state::TuiTranscriptRender>;
}

pub mod git {
    pub use pled_harness_app::state::git::{GIT_COMMITS_CAP, GitShowInfo};

    pub type GitDiffInfo =
        pled_harness_app::state::git::GitDiffInfo<crate::tui_state::TuiRenderedDiff>;
    pub type GitState = pled_harness_app::state::git::GitState<crate::tui_state::TuiRenderedDiff>;
}

pub mod session {
    pub use pled_harness_app::state::session::{
        ChordCode, ChordKey, ChordModifiers, PanelTarget, PendingAttach, PromptBatch,
        SessionContext, UiContext, UserMessageInFlight,
    };

    pub type SessionUiState = pled_harness_app::state::session::SessionState<
        crate::tui_state::TuiTranscriptRender,
        crate::tui_state::TuiRenderedDiff,
    >;
    pub type PanelState = pled_harness_app::state::session::PanelState<
        crate::tui_state::TuiTranscriptRender,
        crate::tui_state::TuiRenderedDiff,
    >;
    pub type PanelDiff =
        pled_harness_app::state::session::PanelDiff<crate::tui_state::TuiRenderedDiff>;
}

pub mod events {
    use std::time::Instant;

    use pled_harness_types::Event;

    use super::{AppState, TuiEventHooks};

    pub fn apply_event(state: &mut AppState, seq: u64, event: Event, now: Instant) -> bool {
        let mut hooks = TuiEventHooks {
            focus: &mut state.focus,
            selection: &mut state.selection,
            attention: &mut state.attention,
        };
        pled_harness_app::state::events::apply_event_with(
            &mut state.core,
            seq,
            event,
            now,
            &mut hooks,
        )
    }
}

use std::ops::{Deref, DerefMut};
use std::time::Instant;

use pled_harness_client::ClientEvent;
use pled_harness_i18n::t;
use pled_harness_render::ColorMode;
use pled_harness_types::{AgentId, Config, Event, LoginStage, SessionSnapshot, ToastLevel};

pub use pled_harness_app::state::{
    AlertKind, BACKGROUND_NOTICE_MIN_MS, BackgroundKind, BackgroundOutcome, BackgroundResult, Cell,
    CellKind, ChordCode, ChordKey, ChordModifiers, ClientState, Connection, EventHooks, FilesState,
    IDLE_DEBOUNCE_MS, InputState, NUM_SLOTS, OVERLAY_GROW_MS, PULSE_FRAMES, PanelTarget,
    PendingAttach, PendingCopy, PendingQuestions, PermExplain, PrefsDelta, PrefsOutbox,
    PromptBatch, QuestionFocus, RECENT_CAP, RESYNC_DEBOUNCE_MS, RailState, RequestBarrier,
    SessionContext, SessionSlot, TOAST_EXIT_MS, TOAST_MAX, TOAST_TTL_SECS, Toast, UiContext,
    UserMessageInFlight, WELCOME_ANIM_MS, background_worth_reporting, is_no_model,
    nearest_supported_effort, turn_alert, zdr_active,
};

pub use crate::tui_state::{
    Focus, Overlay, RenderContext, Selection, ThemePickerStep, TuiRenderedDiff,
    TuiTranscriptRender, VimEffect, VimMode, VimState,
};
pub use git::{GitDiffInfo, GitState};
pub use session::{PanelDiff, PanelState, SessionUiState};
pub use transcript::Transcript;

/// Bridges TUI-only fields (`focus`, `selection`, `attention`) into
/// `pled_harness_app::state` event reducers without borrowing `AppState::core`.
pub(crate) struct TuiEventHooks<'a> {
    pub focus: &'a mut Focus,
    pub selection: &'a mut Selection,
    pub attention: &'a mut crate::notify::Attention,
}

impl EventHooks for TuiEventHooks<'_> {
    fn focused_panel_target(&self) -> Option<PanelTarget> {
        match &*self.focus {
            Focus::Panel { target, .. } => Some(target.clone()),
            _ => None,
        }
    }

    fn highlighted_agent(&self, rail: &RailState) -> Option<AgentId> {
        match &*self.focus {
            Focus::SelectAgent { index } => {
                crate::tui_state::focus::selectable_agent_id_in(rail, *index)
            }
            Focus::Overlay(Overlay::RailOverlay { selected }) => Some(selected.clone()),
            _ => None,
        }
    }

    fn files_menu_open(&self) -> bool {
        matches!(&*self.focus, Focus::Overlay(Overlay::Menu { .. }))
    }

    fn overlay_open(&self) -> bool {
        matches!(&*self.focus, Focus::Overlay(_))
    }

    fn on_agent_finished(&mut self, agent: &AgentId) {
        if let Focus::Panel {
            target: PanelTarget::Agent(id),
            follow,
            ..
        } = &mut *self.focus
            && id == agent
        {
            *follow = false;
        }
    }

    fn on_questions_active(&mut self, active: bool) {
        if active {
            *self.focus = Focus::Overlay(Overlay::QuestionPicker);
        } else if matches!(&*self.focus, Focus::Overlay(Overlay::QuestionPicker)) {
            *self.focus = Focus::Normal;
        }
    }

    fn on_context_cleared(&mut self) {
        self.selection.clear();
        if matches!(
            &*self.focus,
            Focus::SelectAgent { .. }
                | Focus::Panel {
                    target: PanelTarget::Agent(_),
                    ..
                }
        ) {
            *self.focus = Focus::Normal;
        }
    }

    fn on_alert(&mut self, kind: AlertKind, body: &str) {
        self.attention.alert(kind, body);
    }

    fn on_login_progress(&mut self, provider: &str, stage: &pled_harness_types::LoginStage) {
        let Focus::Overlay(Overlay::ModelPalette { palette }) = &mut *self.focus else {
            return;
        };
        let (text, failed) = match stage {
            pled_harness_types::LoginStage::OpenUrl { opened: true, .. } => {
                (t!("tui-login-finish-browser"), false)
            }
            pled_harness_types::LoginStage::OpenUrl { opened: false, .. } => {
                (t!("tui-login-open-url"), false)
            }
            pled_harness_types::LoginStage::Waiting => (t!("tui-login-waiting"), false),
            pled_harness_types::LoginStage::Exchanging => (t!("tui-login-exchanging"), false),
            pled_harness_types::LoginStage::Done { .. } => {
                palette.login = None;
                palette.follow_provider(provider);
                return;
            }
            pled_harness_types::LoginStage::Failed { message } => (message.clone(), true),
        };
        palette.login = Some(crate::ui::model_palette::LoginLine {
            provider: provider.to_string(),
            text,
            failed,
        });
    }
}

pub struct AppState {
    /// Frontend-agnostic client state shared via `pled-harness-app`.
    pub core: ClientState<TuiTranscriptRender, TuiRenderedDiff>,

    pub theme: pled_harness_render::Theme,
    pub keymap: crate::binding::Keymap,
    pub keymap_warnings: Vec<String>,
    /// The scan behind the Import submenu (§5.7): what `pled-harness-import`
    /// discovered plus each entry's conflict status and the apply target.
    pub import: Option<crate::ui::menu::import::ImportScan>,
    /// Terminal size as last seen.
    pub cols: u16,
    pub rows: u16,
    /// Whether the OSC 52 remote clipboard hint toast has already been shown this session.
    pub clipboard_warned: bool,
    /// `ctrl+c` pressed once (exit on second within 2 s).
    pub ctrl_c_at: Option<Instant>,
    /// The double-Esc stop ladder (redesign §9); carries its own deadline.
    pub esc_stop: Option<crate::keys_stop::EscStop>,
    pub(crate) color_mode: ColorMode,
    pub(crate) detected_color_mode: ColorMode,
    pub(crate) render_context: RenderContext,
    pub(crate) render_epoch: u64,
    /// The animation clock a sweep is drawn at (`pled_harness_render::AnimClock`).
    pub anim: pled_harness_render::AnimClock,
    /// Double-Shift detector state for the search (§4.2, redesign §3).
    pub double_shift: crate::double_shift::DoubleShift,
    /// The settings key the search opened the settings screen for.
    pub settings_focus_key: Option<String>,
    /// What the search opened most recently.
    pub search_recents: crate::ui::search::Recents,
    /// The search a hub level was opened from.
    pub search_return: Option<Box<crate::ui::search::SearchState>>,
    /// The terminal's side of inline images.
    pub graphics: crate::tui_state::graphics::Graphics,
    /// Inline transcript images being decoded on blocking threads.
    pub inline_image_jobs: crate::tui_state::image_cache::InlineImageJobs,
    /// Terminal focus, pending notifications and the window title (`crate::notify`).
    pub attention: crate::notify::Attention,

    // Per-session TUI state (kept outside `pled_harness_app::state::SessionState`).
    pub vim: VimState,
    pub focus: Focus,
    pub pasted_images: crate::clipboard_read::PastedImages,
    pub image_strip: crate::tui_state::images::ImageStripState,
    pub selection: Selection,
}

impl Deref for AppState {
    type Target = ClientState<TuiTranscriptRender, TuiRenderedDiff>;

    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

impl DerefMut for AppState {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.core
    }
}

impl AppState {
    pub fn new(config: Config, app_version: String, cols: u16, rows: u16) -> Self {
        let paths = pled_harness_config::Paths::discover();
        let detected_color_mode = ColorMode::detect();
        let color_mode = ColorMode::from_setting(&config.ui.color, detected_color_mode);
        let truecolor = color_mode == ColorMode::Truecolor;
        let (palette, _) = pled_harness_config::theme::load_theme(&paths, &config.theme);
        let theme = pled_harness_render::Theme::from_palette(&palette, truecolor);
        let (keymap, keymap_warnings) = crate::binding::Keymap::from_config(&config.keys);
        let render_context = RenderContext {
            theme: theme.clone(),
            glyphs: crate::tui_state::render::glyphs_for(&config),
            color: color_mode,
            thinking: config.ui.show_thinking,
            expand_hint: crate::tui_state::render::expand_hint_for(&keymap),
            language: pled_harness_i18n::generation(),
        };
        let mut core = ClientState::with_paths(config, app_version, paths, truecolor);
        core.update_notices = true;
        let mut state = Self {
            core,
            theme,
            keymap,
            keymap_warnings,
            import: None,
            cols,
            rows,
            clipboard_warned: false,
            ctrl_c_at: None,
            esc_stop: None,
            color_mode,
            detected_color_mode,
            render_context,
            render_epoch: 0,
            anim: pled_harness_render::AnimClock::default(),
            double_shift: crate::double_shift::DoubleShift::default(),
            settings_focus_key: None,
            search_recents: crate::ui::search::Recents::default(),
            search_return: None,
            // Half blocks at the fallback cell size until the app loop reads
            // the real terminal (`app::run`): tests and headless use never
            // depend on the environment they run in.
            graphics: crate::tui_state::graphics::Graphics::new(
                pled_harness_image::GraphicsProtocol::HalfBlocks,
                pled_harness_image::CellPx::FALLBACK,
            ),
            inline_image_jobs: Default::default(),
            attention: crate::notify::Attention::default(),
            vim: VimState::default(),
            focus: Focus::Normal,
            pasted_images: crate::clipboard_read::PastedImages::new(),
            image_strip: crate::tui_state::images::ImageStripState::default(),
            selection: Selection::default(),
        };
        // Inline images: `[ui] image*`, the protocol and the colour depth.
        let images = state.image_settings();
        state.core.session.transcript.render.set_images(images);
        state
            .core
            .session
            .panel
            .agent_transcript
            .render
            .set_images(images);
        state.image_strip.cells.settings = images;
        state
    }

    pub(crate) fn focused_panel_target_ref(&self) -> Option<&PanelTarget> {
        match &self.focus {
            Focus::Panel { target, .. } => Some(target),
            _ => None,
        }
    }

    pub fn apply_client_event(&mut self, event: ClientEvent, now: Instant) -> bool {
        let mut hooks = TuiEventHooks {
            focus: &mut self.focus,
            selection: &mut self.selection,
            attention: &mut self.attention,
        };
        self.core.apply_client_event_with(event, now, &mut hooks)
    }

    pub fn apply_event(&mut self, seq: u64, event: Event, now: Instant) -> bool {
        let mut hooks = TuiEventHooks {
            focus: &mut self.focus,
            selection: &mut self.selection,
            attention: &mut self.attention,
        };
        self.core.apply_event_with(seq, event, now, &mut hooks)
    }

    pub fn apply_snapshot(&mut self, snapshot: SessionSnapshot, now: Instant) -> bool {
        let mut hooks = TuiEventHooks {
            focus: &mut self.focus,
            selection: &mut self.selection,
            attention: &mut self.attention,
        };
        self.core.apply_snapshot_with(snapshot, now, &mut hooks)
    }

    pub fn apply_login_progress(&mut self, provider: String, stage: LoginStage, now: Instant) {
        let mut hooks = TuiEventHooks {
            focus: &mut self.focus,
            selection: &mut self.selection,
            attention: &mut self.attention,
        };
        self.core
            .apply_login_progress_with(provider, stage, now, &mut hooks);
    }

    pub fn release_resync_barrier(&mut self, retry: bool, now: Instant) {
        let mut hooks = TuiEventHooks {
            focus: &mut self.focus,
            selection: &mut self.selection,
            attention: &mut self.attention,
        };
        self.core
            .release_resync_barrier_with(retry, now, &mut hooks);
    }

    pub fn pulse_lit(&self, now: Instant) -> bool {
        self.core.pulse_lit(now, self.focused_panel_target_ref())
    }

    pub fn needs_anim_tick(&self, now: Instant) -> bool {
        self.core
            .needs_anim_tick(now, self.focused_panel_target_ref())
    }

    pub fn reset_tui_session_state(&mut self) {
        self.vim = VimState::default();
        self.focus = Focus::Normal;
        self.selection = Selection::default();
        self.image_strip = crate::tui_state::images::ImageStripState::default();
        self.anim = pled_harness_render::AnimClock::default();
        self.ctrl_c_at = None;
        self.esc_stop = None;
        let images = self.image_settings();
        self.core.session.transcript.render.set_images(images);
        self.core
            .session
            .panel
            .agent_transcript
            .render
            .set_images(images);
        self.image_strip.cells.settings = images;
    }

    pub fn leave_active_slot(&mut self) {
        self.core.leave_active_slot();
        self.reset_tui_session_state();
    }

    /// The deferred clipboard copy finished — post the toasts draw used to
    /// post inline (§8.1 moved the IO off the frame; the reporting follows it).
    pub fn on_copy_done(&mut self, auto: bool, chars: usize) {
        let detail = auto.then(|| t!("tui-copy-disable-autocopy"));
        self.push_toast(
            ToastLevel::Info,
            t!("tui-copy-done", count = chars),
            detail,
            Instant::now(),
        );
        if crate::clipboard::is_remote_clipboard() && !self.clipboard_warned {
            self.clipboard_warned = true;
            self.push_toast(
                ToastLevel::Warn,
                t!("tui-toast-remote-clipboard-title"),
                Some(crate::clipboard::remote_hint_text()),
                Instant::now(),
            );
        }
    }

    pub fn is_bottom_picker(&self) -> bool {
        matches!(
            &self.focus,
            Focus::Overlay(Overlay::EffortPicker { .. })
                | Focus::Overlay(Overlay::ModePicker { .. })
                | Focus::Overlay(Overlay::QuestionPicker)
                | Focus::Overlay(Overlay::ThemePicker { .. })
        )
    }

    pub fn bottom_picker_height(&self) -> u16 {
        match &self.focus {
            Focus::Overlay(Overlay::EffortPicker { .. })
            | Focus::Overlay(Overlay::ModePicker { .. }) => 7,
            Focus::Overlay(Overlay::ThemePicker { .. }) => 12,
            // Header chip + wrapped question + two rows per option + the
            // free-text plaque + hint, capped — the options window scrolls.
            Focus::Overlay(Overlay::QuestionPicker) => self
                .questions
                .current()
                .map(|q| {
                    crate::ui::question_picker::height(q, self.questions.len(), self.picker_width())
                        .min(18) as u16
                })
                .unwrap_or(0),
            _ => 0,
        }
    }

    /// Width the bottom picker will occupy: the dialog column, or the full
    /// screen row when an open panel owns the column (mirrors `ui::draw`).
    fn picker_width(&self) -> usize {
        let tier = crate::layout::WidthTier::for_width(self.cols);
        let rail_w = tier.rail_width();
        let left_w = if rail_w > 0 && self.cols > rail_w + 2 {
            self.cols - rail_w - 2
        } else {
            self.cols
        };
        let panel_open = (self.panel.target.is_some() || matches!(self.focus, Focus::Panel { .. }))
            && !self.agent_replaces_dialog();
        if !panel_open {
            return left_w as usize;
        }
        match tier.dialog_share_with_panel() {
            0 => self.cols as usize,
            share => (left_w.saturating_sub(1) as usize * share as usize / 100).max(1),
        }
    }
}
