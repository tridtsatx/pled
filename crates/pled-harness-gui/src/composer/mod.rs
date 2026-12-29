//! Multi-line prompt composer entity for Pled Harness GUI: soft-wrapping IME input,
//! caret-anchored `/` command/skill and `@` file popups, clipboard image paste
//! and file drop chips, lightbox preview, queued steer chips, and footer controls.

mod action_state;
mod actions;
mod attachments_render;
pub mod chips;
pub mod drafts;
mod footer;
mod ime;
pub mod logic;
mod menus;
mod model_chip;
pub use model_chip::fusion_tooltip;
mod shell;
mod shell_complete;
mod shell_history;
pub mod trigger_state;
pub mod types;
mod wheel;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, CursorStyle, Entity, ExternalPaths, FocusHandle, MouseButton,
    MouseUpEvent, Pixels, SharedString, Window, div, px,
};
use pled_harness_app::at_complete::AtCandidate;
use pled_harness_i18n::t;
use pled_harness_types::Mode;

use crate::ladybug::LadybugView;
use crate::lightbox::{LightboxContent, render_lightbox};
use crate::theme::{ActiveTheme as _, mix};
use crate::voice::VoiceUiState;
use crate::widgets::text_input::clamp_char_boundary;
use crate::widgets::{TextInput, TextInputStyle};

use attachments_render::{render_attachment_row, render_queued_steers};
use chips::{AttachmentList, QueuedSteerList};
use footer::{FooterState, render_footer, render_hint_line};
use logic::{RankedCommand, RankedFile};
use menus::{compute_effort_anchor_from_footer, render_completion_popover};
use shell::ShellState;
use trigger_state::TriggerMenuState;
use wheel::WheelStepper;

pub use drafts::{MAX_DRAFTS, SessionDraft, SessionDraftStore};
pub use types::{
    AttachRejection, COMPOSER_FILLED_CONTEXT, COMPOSER_KEY_CONTEXT, ComposerCommand, ComposerEvent,
    ComposerFile, ComposerImage, FileCandidates, FileCandidatesProvider,
};

type PasteEditorOpenCallback = Rc<dyn Fn(u64, String, String, &mut Window, &mut App)>;
pub use wheel::WheelStep;

pub(super) enum CachedPopupItems {
    Slash(Vec<RankedCommand>),
    Mention(Vec<RankedFile>),
}

impl CachedPopupItems {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Slash(v) => v.len(),
            Self::Mention(v) => v.len(),
        }
    }
}

/// Multi-line prompt composer entity.
pub struct Composer {
    pub(super) input: TextInput,
    lightbox_focus: FocusHandle,
    pub(super) commands: Vec<ComposerCommand>,
    pub(super) file_candidates: FileCandidates,
    pub(super) changed_files: HashSet<String>,
    pub(super) menu_state: TriggerMenuState,
    pub(super) popup_items: Option<CachedPopupItems>,
    pub(super) popup_selected: usize,
    pub(super) attachments: AttachmentList,
    pub(super) image_previews: HashMap<u64, Arc<gpui::Image>>,
    pub(super) drafts: drafts::SessionDraftStore,
    pub(super) active_draft_session: Option<pled_harness_types::SessionId>,
    pub(super) editing_paste_chip_id: Option<u64>,
    pub(super) on_open_paste_editor: Option<PasteEditorOpenCallback>,
    lightbox_chip_id: Option<u64>,
    pub(super) queued_steers: QueuedSteerList,
    pub(super) busy: bool,
    pub(super) esc_armed_at: Option<Instant>,
    pub(super) ctrl_enter_armed_at: Option<Instant>,
    pub(super) beginner_mode: bool,
    /// The last [`ComposerEvent::MentionPopup`] state the host was told about.
    mention_reported: bool,
    /// Shell-mode (`!cmd`) history and Tab-completion state.
    shell: ShellState,
    model_label: SharedString,
    model_badge: model_chip::ModelBadge,
    effort_label: SharedString,
    mode_label: SharedString,
    /// Wheel accumulators of the effort and permission-mode chips.
    effort_wheel: WheelStepper,
    mode_wheel: WheelStepper,
    card_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    footer_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The ladybug walking the card's border, while it does; dropped on the first render after.
    ladybug: Option<Entity<LadybugView>>,
    /// The daemon reads this computer's files (`false` in a remote window): dropped files and
    /// folders are attached by path, where a remote window uploads files (no folders) to the
    /// host; and `!` drafts complete paths from this disk.
    local_files: bool,
    /// Active desktop voice capture/transcription indicator rendered in the footer.
    voice_state: VoiceUiState,
    /// Whether continuous Live voice mode is enabled in `[voice].live_mode`.
    voice_live_enabled: bool,
    /// Byte range currently occupied by an active voice draft inside `self.input`.
    pub(super) voice_span: Option<VoiceDraftSpan>,
}

#[derive(Clone)]
pub(super) struct VoiceDraftSpan {
    range: Range<usize>,
    needs_leading_space: bool,
}

impl Composer {
    /// Creates a new composer entity with default command list and labels.
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input =
            TextInput::new_with_focus(t!("composer-placeholder-idle"), true, cx.focus_handle())
                .style(TextInputStyle::Bare)
                .key_context(COMPOSER_KEY_CONTEXT)
                .line_height(px(21.0))
                .min_height(px(28.0))
                .max_height(px(240.0));

        Self {
            input,
            lightbox_focus: cx.focus_handle(),
            commands: ComposerCommand::from_app_commands(),
            file_candidates: FileCandidates::default(),
            changed_files: HashSet::new(),
            menu_state: TriggerMenuState::default(),
            popup_items: None,
            popup_selected: 0,
            attachments: AttachmentList::new(),
            image_previews: HashMap::new(),
            drafts: drafts::SessionDraftStore::new(),
            active_draft_session: None,
            editing_paste_chip_id: None,
            on_open_paste_editor: None,
            lightbox_chip_id: None,
            queued_steers: QueuedSteerList::default(),
            busy: false,
            esc_armed_at: None,
            ctrl_enter_armed_at: None,
            beginner_mode: false,
            mention_reported: false,
            shell: ShellState::default(),
            model_label: SharedString::from(t!("composer-model-select")),
            model_badge: model_chip::ModelBadge::default(),
            effort_label: SharedString::from(t!("composer-effort-default")),
            mode_label: SharedString::new_static(Mode::default().as_str()),
            effort_wheel: WheelStepper::default(),
            mode_wheel: WheelStepper::default(),
            card_bounds: Rc::new(Cell::new(None)),
            footer_bounds: Rc::new(Cell::new(None)),
            ladybug: None,
            local_files: true,
            voice_state: VoiceUiState::Idle,
            voice_live_enabled: false,
            voice_span: None,
        }
    }

    /// `false` in a remote window: the host cannot read this computer's files, so images are
    /// sent as bytes and other files are uploaded first (folders cannot be attached), and `!`
    /// drafts get no path completion from this disk.
    pub fn set_local_files(&mut self, local: bool) {
        self.local_files = local;
    }

    /// Lets the ladybug walk the card's border once (a walk already under way is restarted).
    pub fn show_ladybug(&mut self, cx: &mut Context<Self>) {
        self.ladybug = Some(cx.new(|_| LadybugView::new()));
        cx.notify();
    }

    /// Replaces the slash command and skill entries shown in the `/` popup.
    pub fn set_commands(&mut self, commands: Vec<ComposerCommand>, cx: &mut Context<Self>) {
        self.commands = commands;
        self.refresh_popup_items();
        cx.notify();
    }

    /// Replaces the `@` file candidate source (`Vec<AtCandidate>`, `Arc<FileIndex>`,
    /// `FileIndex`, or [`FileCandidates::Provider`]).
    pub fn set_file_candidates(
        &mut self,
        source: impl Into<FileCandidates>,
        cx: &mut Context<Self>,
    ) {
        self.file_candidates = source.into();
        self.refresh_popup_items();
        cx.notify();
    }

    /// Convenience setter for a closure-backed `@` file candidate provider.
    pub fn set_file_candidate_provider(
        &mut self,
        provider: impl Fn(&str) -> Vec<AtCandidate> + 'static,
        cx: &mut Context<Self>,
    ) {
        self.set_file_candidates(FileCandidates::provider(provider), cx);
    }

    /// Marks relative file paths changed during the session (shown with a yellow badge in `@`).
    pub fn set_changed_files(&mut self, changed: HashSet<String>, cx: &mut Context<Self>) {
        self.changed_files = changed;
        cx.notify();
    }

    /// Updates busy/streaming state; clears queued steer chips and Esc arming when idle.
    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        if self.busy == busy {
            return;
        }
        self.busy = busy;
        self.input.set_placeholder(if busy {
            t!("composer-placeholder-busy")
        } else {
            t!("composer-placeholder-idle")
        });
        if !busy {
            self.esc_armed_at = None;
            self.ctrl_enter_armed_at = None;
            self.queued_steers.clear();
        }
        cx.notify();
    }

    /// Updates whether Beginner Mode hides mode/effort controls and disables Shift+Tab cycling.
    pub fn set_beginner_mode(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.beginner_mode == on {
            return;
        }
        self.beginner_mode = on;
        cx.notify();
    }

    /// Synchronizes queued steer preview chips from external app state.
    pub fn set_queued_steers(&mut self, steers: Vec<SharedString>, cx: &mut Context<Self>) {
        self.queued_steers
            .set_all(steers.into_iter().map(|s| s.to_string()));
        cx.notify();
    }

    /// Sets the pretty model label displayed in the footer (e.g. `"Opus 5.5"`).
    pub fn set_model_label(&mut self, label: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.model_label = label.into();
        cx.notify();
    }

    /// Sets the pretty reasoning-effort label displayed in the footer (e.g. `"High"`).
    pub fn set_effort_label(&mut self, label: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.effort_label = label.into();
        cx.notify();
    }

    /// Sets the permission-mode chip label displayed in the footer (e.g. `"Build"`, `"Auto"`).
    pub fn set_mode_label(&mut self, label: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.mode_label = label.into();
        cx.notify();
    }

    /// Focuses the composer's text input inside `window`.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.focus(window, cx);
    }

    /// Returns the composer text input's focus handle.
    pub fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.input.focus_handle_ref().clone()
    }

    /// Returns window-space anchor bounds for the footer's Effort button.
    pub fn effort_anchor_bounds(&self, window: &Window, cx: &App) -> Bounds<Pixels> {
        compute_effort_anchor_from_footer(
            self.footer_bounds.get(),
            crate::frame::bounds(window, cx),
            self.effort_label.len(),
        )
    }

    /// Replaces the draft text programmatically, places the caret at the end, and syncs popups.
    pub fn set_text(&mut self, text: impl AsRef<str>, cx: &mut Context<Self>) {
        self.input.set_text(text.as_ref(), None);
        self.voice_span = None;
        self.clear_esc_armed();
        self.menu_state.reset();
        self.sync_active_menu(true);
        cx.notify();
    }

    /// Inserts `text` at the current caret/selection (used for "Quote in reply").
    pub fn insert_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.input.insert_text(text, None);
        self.clear_esc_armed();
        self.sync_active_menu(true);
        cx.notify();
    }

    /// Returns the current draft text.
    pub fn text(&self) -> &str {
        self.input.text()
    }

    /// Registers the host callback invoked when the user clicks a pasted-text chip.
    pub fn set_on_open_paste_editor(
        &mut self,
        handler: impl Fn(u64, String, String, &mut Window, &mut App) + 'static,
    ) {
        self.on_open_paste_editor = Some(Rc::new(handler));
    }

    /// Clears the draft text, attachments, popup state, and lightbox.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.input.clear(None);
        self.voice_span = None;
        self.clear_attachments(cx);
        self.lightbox_chip_id = None;
        self.editing_paste_chip_id = None;
        self.menu_state.reset();
        self.popup_items = None;
        self.popup_selected = 0;
        self.clear_esc_armed();
        cx.notify();
    }

    /// Updates the footer's voice indicator snapshot, notifying only on change.
    pub fn set_voice_state(&mut self, state: VoiceUiState, cx: &mut Context<Self>) {
        if self.voice_state != state {
            self.voice_state = state;
            cx.notify();
        }
    }

    /// Shows the subtle Live-mode indicator dot on the idle mic button.
    pub fn set_voice_live_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.voice_live_enabled != enabled {
            self.voice_live_enabled = enabled;
            cx.notify();
        }
    }

    fn ensure_voice_span(&mut self) -> VoiceDraftSpan {
        if let Some(span) = self.voice_span.clone() {
            return span;
        }
        let text = self.input.text();
        let cursor = clamp_char_boundary(text, self.input.cursor_offset());
        let before = &text[..cursor];
        let needs_leading_space = !before.is_empty() && !before.ends_with(char::is_whitespace);
        let span = VoiceDraftSpan {
            range: cursor..cursor,
            needs_leading_space,
        };
        self.voice_span = Some(span.clone());
        span
    }

    fn clamped_voice_range(&self, raw: &Range<usize>) -> Range<usize> {
        let text = self.input.text();
        if raw.start > text.len() || raw.end > text.len() || raw.start > raw.end {
            let end = text.len();
            return end..end;
        }
        let start = clamp_char_boundary(text, raw.start);
        let end = clamp_char_boundary(text, raw.end).max(start);
        start..end
    }

    /// Updates the in-progress voice transcription span without disturbing surrounding draft text.
    pub fn apply_voice_partial(&mut self, text: &str, cx: &mut Context<Self>) {
        let trimmed = text.trim();
        if trimmed.is_empty() && self.voice_span.is_none() {
            return;
        }
        let mut span = self.ensure_voice_span();
        let range = self.clamped_voice_range(&span.range);
        let inserted = if span.needs_leading_space && !trimmed.is_empty() {
            format!(" {trimmed}")
        } else {
            trimmed.to_owned()
        };
        self.input
            .replace_utf8_range(range.clone(), &inserted, None);
        span.range = range.start..(range.start + inserted.len());
        self.voice_span = Some(span);
        self.sync_active_menu(true);
        cx.notify();
    }

    /// Commits the final transcription text and closes the active voice span.
    pub fn commit_voice_final(&mut self, text: &str, cx: &mut Context<Self>) {
        let trimmed = text.trim();
        let span = self.voice_span.take().unwrap_or_else(|| {
            let buf = self.input.text();
            let cursor = clamp_char_boundary(buf, self.input.cursor_offset());
            let before = &buf[..cursor];
            let needs_leading_space = !before.is_empty() && !before.ends_with(char::is_whitespace);
            VoiceDraftSpan {
                range: cursor..cursor,
                needs_leading_space,
            }
        });
        let range = self.clamped_voice_range(&span.range);
        let inserted = if span.needs_leading_space && !trimmed.is_empty() {
            format!(" {trimmed}")
        } else {
            trimmed.to_owned()
        };
        self.input.replace_utf8_range(range, &inserted, None);
        self.clear_esc_armed();
        self.sync_active_menu(true);
        cx.notify();
    }

    /// Removes any uncommitted partial voice text from the draft.
    pub fn cancel_voice_span(&mut self, cx: &mut Context<Self>) {
        let Some(span) = self.voice_span.take() else {
            return;
        };
        let range = self.clamped_voice_range(&span.range);
        self.input.replace_utf8_range(range, "", None);
        self.sync_active_menu(true);
        cx.notify();
    }

    /// Returns `true` when the `/` command or `@` file completion popover is currently open.
    pub fn has_open_menu(&self) -> bool {
        self.menu_state.is_open()
    }

    /// Dismisses the active completion popover if open. Returns `true` when one was closed.
    pub fn dismiss_menu_if_open(&mut self, cx: &mut Context<Self>) -> bool {
        if self.menu_state.dismiss() {
            self.popup_items = None;
            self.popup_selected = 0;
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Returns `true` when the composer image lightbox is currently open.
    pub fn is_lightbox_open(&self) -> bool {
        self.lightbox_chip_id.is_some()
    }

    /// Closes the image lightbox if currently open. Returns `true` when it was closed.
    pub fn close_lightbox_if_open(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.lightbox_chip_id.is_some() {
            self.close_lightbox(window, cx);
            true
        } else {
            false
        }
    }

    /// Syncs the "Press Esc again to stop" hint state from the hosting shell.
    pub fn set_esc_armed(&mut self, armed: bool, cx: &mut Context<Self>) {
        let next = armed.then(Instant::now);
        if self.esc_armed_at.is_some() != next.is_some() {
            self.esc_armed_at = next;
            cx.notify();
        }
    }

    /// Tells the host when the `@` popup opens or closes (edge only), so it can walk the
    /// project for the files the popup lists.
    fn report_mention_popup(&mut self, cx: &mut Context<Self>) {
        let open = self
            .menu_state
            .active()
            .is_some_and(|trigger| trigger.kind == logic::TriggerKind::Mention);
        if open != self.mention_reported {
            self.mention_reported = open;
            cx.emit(ComposerEvent::MentionPopup { open });
        }
    }

    pub(super) fn clear_esc_armed(&mut self) {
        self.esc_armed_at = None;
    }

    pub(super) fn emit_stop(&mut self, cx: &mut Context<Self>) {
        self.esc_armed_at = None;
        cx.emit(ComposerEvent::Stop);
        cx.notify();
    }

    pub(super) fn dismiss_active_menu(&mut self, cx: &mut Context<Self>) {
        let _ = self.dismiss_menu_if_open(cx);
    }

    pub(super) fn set_menu_selection(&mut self, index: usize, cx: &mut Context<Self>) {
        let len = self.popup_items.as_ref().map_or(0, CachedPopupItems::len);
        if index < len && self.popup_selected != index {
            self.popup_selected = index;
            cx.notify();
        }
    }

    pub(super) fn open_lightbox(
        &mut self,
        chip_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .attachments
            .get(chip_id)
            .and_then(|c| c.as_image())
            .is_some()
        {
            self.lightbox_chip_id = Some(chip_id);
            window.focus(&self.lightbox_focus, cx);
            cx.notify();
        }
    }

    pub(super) fn close_lightbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lightbox_chip_id.take().is_some() {
            self.input.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn remove_attachment(&mut self, chip_id: u64, cx: &mut Context<Self>) {
        if self.attachments.remove_by_id(chip_id).is_some() {
            if let Some(preview) = self.image_previews.remove(&chip_id) {
                preview.remove_asset(cx);
            }
            if self.lightbox_chip_id == Some(chip_id) {
                self.lightbox_chip_id = None;
            }
            if self.editing_paste_chip_id == Some(chip_id) {
                self.editing_paste_chip_id = None;
            }
            cx.notify();
        }
    }

    pub(super) fn clear_attachments(&mut self, cx: &mut App) {
        self.attachments.drain_all();
        for (_, preview) in self.image_previews.drain() {
            preview.remove_asset(cx);
        }
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let entity_id = cx.entity_id();
        if self
            .ladybug
            .as_ref()
            .is_some_and(|bug| bug.read(cx).is_done())
        {
            self.ladybug = None;
        }
        self.report_mention_popup(cx);
        let placeholder = if self.busy {
            t!("composer-placeholder-busy")
        } else {
            t!("composer-placeholder-idle")
        };
        if self.input.placeholder().as_ref() != placeholder.as_str() {
            self.input.set_placeholder(placeholder);
        }
        let shell_mode = logic::input_mode(self.input.text()) == logic::InputMode::Shell;
        let can_send = logic::can_submit(self.input.text(), !self.attachments.is_empty());

        let queued_row = render_queued_steers(self.queued_steers.items(), &theme, cx);
        let attach_row =
            render_attachment_row(self.attachments.items(), &self.image_previews, &theme, cx);

        let key_context = if self.input.is_empty() {
            COMPOSER_KEY_CONTEXT.to_owned()
        } else {
            format!("{COMPOSER_KEY_CONTEXT} {COMPOSER_FILLED_CONTEXT}")
        };
        let editor = div()
            .id(("composer-input", entity_id))
            .key_context(key_context.as_str())
            .track_focus(self.input.focus_handle_ref())
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|composer, event, window, cx| {
                    composer.clear_esc_armed();
                    composer.input.handle_mouse_down(event, window, cx);
                    composer.sync_active_menu(false);
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|composer, _: &MouseUpEvent, _, _| {
                    composer.input.handle_mouse_up();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|composer, _: &MouseUpEvent, _, _| {
                    composer.input.handle_mouse_up();
                }),
            )
            .on_mouse_move(cx.listener(|composer, event, window, cx| {
                if composer.input.handle_mouse_move(event, window) {
                    composer.sync_active_menu(false);
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(|composer, event, _window, cx| {
                if composer.input.handle_scroll(event) {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .w_full()
            .pt(theme.spacing.s12)
            .px(theme.spacing.s12)
            .pb(theme.spacing.s4)
            .text_size(theme.font_sizes.fs_14)
            .line_height(px(21.0))
            .text_color(theme.fg_strong)
            .overflow_hidden()
            .child(self.input.render_element(cx.entity(), cx));

        let footer = render_footer(
            FooterState {
                mode_label: &self.mode_label,
                model_label: &self.model_label,
                model_badge: &self.model_badge,
                effort_label: &self.effort_label,
                action: action_state::footer_action(self.busy, can_send),
                shell_mode,
                voice_state: &self.voice_state,
                voice_live_enabled: self.voice_live_enabled,
                beginner_mode: self.beginner_mode,
            },
            &theme,
            cx,
        );

        let footer_bounds_ref = self.footer_bounds.clone();
        let footer_box = div()
            .w_full()
            .min_w_0()
            .on_children_prepainted(move |children_bounds, _window, _cx| {
                if let Some(first) = children_bounds.first() {
                    footer_bounds_ref.set(Some(*first));
                }
            })
            .child(footer);

        let card = div()
            .id(("composer-card", entity_id))
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .rounded(theme.components.composer.radius)
            .border(theme.components.composer.border_width)
            // A quiet neutral frame that does not light up on focus; a shell draft gets the
            // stronger neutral line so the mode reads without a colour.
            .border_color(if shell_mode {
                theme.line_strong
            } else {
                theme.components.composer.border_color
            })
            .bg(theme.components.composer.bg)
            .drag_over::<ExternalPaths>(move |style, _, _, cx| {
                let t = cx.theme();
                style
                    .border_color(t.accent)
                    .bg(mix(t.surface_2, t.accent, 0.06))
            })
            .on_drop(cx.listener(Self::handle_external_paths_drop))
            .children(attach_row)
            .child(editor)
            .child(footer_box)
            .children(self.ladybug.clone());

        let card_bounds_ref = self.card_bounds.clone();
        let card_box = div()
            .w_full()
            .min_w_0()
            .on_children_prepainted(move |children_bounds, _window, _cx| {
                if let Some(first) = children_bounds.first() {
                    card_bounds_ref.set(Some(*first));
                }
            })
            .child(card);

        let hint = render_hint_line(
            self.esc_armed_at.is_some(),
            self.is_ctrl_enter_armed(),
            &theme,
        );
        let menu_anchor = self.card_bounds.get().or_else(|| self.input.last_bounds());
        let menu_width = self
            .card_bounds
            .get()
            .map(|b| b.size.width)
            .filter(|w| f32::from(*w) > 100.0);
        let popover = render_completion_popover(
            entity_id,
            menu_anchor,
            menu_width,
            self.menu_snapshot(),
            cx.weak_entity(),
        );

        let lightbox = self
            .lightbox_chip_id
            .and_then(|id| self.attachments.get(id))
            .map(|chip| {
                let image = self
                    .image_previews
                    .get(&chip.id)
                    .map(|handle| handle.clone().into());
                let content = LightboxContent {
                    id: chip.id,
                    name: chip.display_name.clone().into(),
                    meta: chip.meta_label.clone().into(),
                    image,
                };
                render_lightbox(
                    content,
                    Self::close_lightbox,
                    &self.lightbox_focus,
                    &theme,
                    window,
                    cx,
                )
            });

        let max_wrap_w = f32::from(theme.layout.read_w) + 2.0 * f32::from(theme.spacing.s24);
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .min_w_0()
            .max_w(px(max_wrap_w))
            .mx_auto()
            .px(theme.spacing.s24)
            .pt(theme.spacing.s8)
            // Air under the card: the field must not sit on the window's bottom edge.
            .pb(theme.spacing.s16)
            .children(queued_row)
            .child(card_box)
            .children(hint)
            .child(popover)
            .children(lightbox)
    }
}

#[cfg(test)]
#[path = "composer_tests.rs"]
mod composer_tests;
