//! Keyboard routing, completion acceptance, submission, clipboard image paste,
//! and drag-and-drop file attachment handlers for [`super::Composer`].

use std::path::Path;
use std::sync::Arc;

use gpui::{ClipboardEntry, Context, ExternalPaths, KeyDownEvent, Window};
use pled_harness_i18n::t;

use super::action_state::{
    CtrlEnterAction, DOUBLE_CTRL_ENTER_WINDOW_MS, UpArrowAction, ctrl_enter_action,
    merge_recalled_text, up_arrow_action,
};
use super::chips::{
    AttachmentChip, AttachmentKind, AttachmentList, MAX_ATTACHMENTS, remote_rejection,
};
use super::logic::{
    CommandAccept, MAX_POPUP_ITEMS, TriggerKind, apply_mention_completion, can_submit,
    command_accept_behavior, filter_commands, highlight_file_candidates, mention_popup_limit,
    rank_file_candidates, step_popup_selection,
};
use super::menus::{ActiveMenuSnapshot, build_mention_snapshot, build_slash_snapshot};
use super::types::{AttachRejection, ComposerEvent, ComposerImage};
use super::{CachedPopupItems, Composer};

impl Composer {
    pub(super) fn sync_active_menu(&mut self, text_edited: bool) {
        let text = self.input.text();
        let caret = self.input.cursor_offset();
        let (trigger_changed, key_changed) = if text_edited {
            self.menu_state.on_text_edit(text, caret)
        } else {
            self.menu_state.on_caret_move(text, caret)
        };

        if !self.menu_state.is_open() {
            self.popup_items = None;
            self.popup_selected = 0;
            return;
        }

        if trigger_changed || text_edited {
            self.refresh_popup_items();
            if key_changed || trigger_changed {
                self.popup_selected = 0;
            }
        }
    }

    pub(super) fn refresh_popup_items(&mut self) {
        let Some(trigger) = self.menu_state.active() else {
            self.popup_items = None;
            self.popup_selected = 0;
            return;
        };
        let items = match trigger.kind {
            TriggerKind::Slash => CachedPopupItems::Slash(filter_commands(
                &self.commands,
                &trigger.query,
                MAX_POPUP_ITEMS,
            )),
            TriggerKind::Mention => {
                let (raw, needs_filter) = self.file_candidates.query(&trigger.query);
                let limit = mention_popup_limit(&trigger.query);
                let ranked = if needs_filter {
                    rank_file_candidates(&raw, &trigger.query, limit)
                } else {
                    highlight_file_candidates(raw, &trigger.query, limit)
                };
                CachedPopupItems::Mention(ranked)
            }
        };
        let len = items.len();
        self.popup_items = Some(items);
        if len == 0 {
            self.popup_selected = 0;
        } else if self.popup_selected >= len {
            self.popup_selected = len - 1;
        }
    }

    pub(super) fn menu_snapshot(&self) -> Option<ActiveMenuSnapshot> {
        self.menu_state.active()?;
        match self.popup_items.as_ref()? {
            CachedPopupItems::Slash(ranked) => Some(build_slash_snapshot(
                &self.commands,
                ranked,
                self.popup_selected,
            )),
            CachedPopupItems::Mention(ranked) => Some(build_mention_snapshot(
                ranked,
                &self.changed_files,
                self.popup_selected,
                self.file_candidates.is_indexing(),
            )),
        }
    }

    pub(crate) fn submit(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (text, images, files) = self.attachments.compose_submit_payload(self.input.text());
        let attached = images.len() + files.len();
        if text.is_empty() && attached == 0 {
            return;
        }
        // A bare `!` is a shell draft with no command yet: nothing to run, and not a message.
        if !can_submit(&text, attached > 0) {
            return;
        }
        if attached == 0 {
            self.record_submit(&text, cx);
        }
        let steer = self.busy;
        if steer {
            let preview = if !text.is_empty() {
                text.clone()
            } else if files.is_empty() {
                t!("composer-steer-images", count = images.len())
            } else {
                t!("composer-steer-attachments", count = attached)
            };
            self.queued_steers.push(preview);
        }

        self.input.clear(Some(window));
        self.voice_span = None;
        self.clear_attachments(cx);
        self.menu_state.reset();
        self.popup_items = None;
        self.popup_selected = 0;
        self.clear_esc_armed();

        cx.emit(ComposerEvent::Submit {
            text,
            images,
            files,
            steer,
        });
        cx.notify();
    }

    pub(super) fn is_ctrl_enter_armed(&self) -> bool {
        self.ctrl_enter_armed_at.is_some_and(|at| {
            at.elapsed() <= std::time::Duration::from_millis(DOUBLE_CTRL_ENTER_WINDOW_MS)
        })
    }

    pub(crate) fn submit_now(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.submit_now_inner(window, cx, true);
    }

    fn submit_now_inner(&mut self, window: &Window, cx: &mut Context<Self>, arm: bool) {
        let (text, images, files) = self.attachments.compose_submit_payload(self.input.text());
        let attached = images.len() + files.len();
        if (text.is_empty() && attached == 0) || !can_submit(&text, attached > 0) {
            return;
        }
        if attached == 0 {
            self.record_submit(&text, cx);
        }
        self.input.clear(Some(window));
        self.voice_span = None;
        self.clear_attachments(cx);
        self.menu_state.reset();
        self.popup_items = None;
        self.popup_selected = 0;
        self.clear_esc_armed();
        self.ctrl_enter_armed_at = arm.then(std::time::Instant::now);

        cx.emit(ComposerEvent::SendNow {
            text,
            images,
            files,
        });
        cx.notify();
    }

    pub(crate) fn send_queued_now(&mut self, cx: &mut Context<Self>) {
        if self.queued_steers.is_empty() {
            return;
        }
        self.ctrl_enter_armed_at = Some(std::time::Instant::now());
        cx.emit(ComposerEvent::SendQueuedNow);
        cx.notify();
    }

    fn handle_ctrl_enter(&mut self, window: &Window, cx: &mut Context<Self>) {
        let can_send = can_submit(self.input.text(), !self.attachments.is_empty());
        match ctrl_enter_action(
            self.busy,
            can_send,
            self.queued_steers.len(),
            self.ctrl_enter_armed_at,
            std::time::Instant::now(),
        ) {
            CtrlEnterAction::SubmitIdle => self.submit(window, cx),
            CtrlEnterAction::SendNow => self.submit_now(window, cx),
            CtrlEnterAction::SendQueuedNow => self.send_queued_now(cx),
            CtrlEnterAction::InterruptAndRunNow => {
                self.ctrl_enter_armed_at = None;
                if can_send {
                    self.submit_now_inner(window, cx, false);
                }
                cx.emit(ComposerEvent::InterruptAndRunNow);
                cx.notify();
            }
            CtrlEnterAction::Ignore => {}
        }
    }

    /// Puts a queued message the host pulled out of its prompt queue (after
    /// [`ComposerEvent::RecallQueued`]) back into the input with the caret at the end, its
    /// images and files as chips again.
    pub fn restore_queued_message(
        &mut self,
        text: &str,
        images: Vec<pled_harness_types::ImageSource>,
        files: Vec<pled_harness_types::FileAttachment>,
        cx: &mut Context<Self>,
    ) {
        for image in images {
            self.restore_queued_image(image);
        }
        for file in files {
            match file {
                pled_harness_types::FileAttachment::Path { path } => {
                    // Gone since it was queued: the chip is simply not restored.
                    let _ = self.attach_path(Path::new(&path));
                }
                pled_harness_types::FileAttachment::Upload { hash, name } => {
                    self.attachments.push_uploaded(name, hash, None);
                }
            }
        }
        let merged = merge_recalled_text(text, self.input.text());
        self.set_text(merged, cx);
    }

    /// Puts a queued image back as a chip. The GUI only queues `Path` and `Bytes`
    /// sources (`convert_composer_images`); a daemon-side `Stored` one has no bytes here.
    fn restore_queued_image(&mut self, image: pled_harness_types::ImageSource) {
        match image {
            pled_harness_types::ImageSource::Path(path) => {
                let _ = self.attach_path(&path);
            }
            pled_harness_types::ImageSource::Bytes { mime, data } => {
                let Some(id) = self.attachments.push_image(ComposerImage {
                    bytes: Arc::from(data),
                    mime,
                    name: None,
                    path: None,
                }) else {
                    return;
                };
                let preview = self
                    .attachments
                    .get(id)
                    .and_then(AttachmentChip::as_image)
                    .and_then(ComposerImage::to_gpui_image);
                if let Some(handle) = preview {
                    self.image_previews.insert(id, handle);
                }
            }
            pled_harness_types::ImageSource::Stored { .. } => {}
        }
    }

    /// Up on a blank draft: drops the newest queued chip locally (the host
    /// resyncs the authoritative list) and asks the host for its raw text.
    fn recall_queued(&mut self, cx: &mut Context<Self>) {
        let _ = self.queued_steers.pop_last();
        cx.emit(ComposerEvent::RecallQueued);
        cx.notify();
    }

    pub(super) fn accept_menu_item(
        &mut self,
        index: usize,
        via_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(trigger) = self.menu_state.active().cloned() else {
            return;
        };
        match self.popup_items.as_ref() {
            Some(CachedPopupItems::Slash(ranked)) => {
                let Some(item) = ranked.get(index) else {
                    return;
                };
                let Some(cmd) = self.commands.get(item.index).cloned() else {
                    return;
                };
                match command_accept_behavior(&cmd, via_tab) {
                    CommandAccept::Run(cmd_text) => {
                        let (_, images, files) = self.attachments.compose_submit_payload("");
                        self.input.clear(Some(window));
                        self.clear_attachments(cx);
                        self.menu_state.reset();
                        self.popup_items = None;
                        self.popup_selected = 0;
                        cx.emit(ComposerEvent::Submit {
                            text: cmd_text,
                            images,
                            files,
                            steer: self.busy,
                        });
                    }
                    CommandAccept::Insert(completed) => {
                        self.input.replace_utf8_range(
                            trigger.from..trigger.to,
                            &completed,
                            Some(window),
                        );
                        self.sync_active_menu(true);
                    }
                }
                self.input.focus(window, cx);
                cx.notify();
            }
            Some(CachedPopupItems::Mention(ranked)) => {
                let Some(item) = ranked.get(index) else {
                    return;
                };
                let candidate = item.candidate.clone();
                let (next_text, next_caret) = apply_mention_completion(
                    self.input.text(),
                    trigger.from,
                    trigger.to,
                    &candidate,
                );
                let inserted_end = next_caret.min(next_text.len());
                let inserted_slice = &next_text[trigger.from..inserted_end];
                self.input.replace_utf8_range(
                    trigger.from..trigger.to,
                    inserted_slice,
                    Some(window),
                );
                self.sync_active_menu(true);
                self.input.focus(window, cx);
                cx.notify();
            }
            None => {}
        }
    }

    pub(super) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let key = ks.key.as_str();
        let mods = &ks.modifiers;
        let primary_mod = mods.control || mods.platform;

        if key != "escape" && self.esc_armed_at.is_some() {
            self.clear_esc_armed();
            cx.notify();
        }
        let is_ctrl_enter = key == "enter" && primary_mod && !mods.shift && !mods.alt;
        if !is_ctrl_enter && self.ctrl_enter_armed_at.is_some() {
            self.ctrl_enter_armed_at = None;
            cx.notify();
        }

        // 1. Completion popup keyboard navigation.
        if self.menu_state.is_open() {
            let count = self.popup_items.as_ref().map_or(0, CachedPopupItems::len);
            match key {
                "down" if !mods.modified() => {
                    if count > 0 {
                        self.popup_selected = step_popup_selection(self.popup_selected, count, 1);
                        cx.notify();
                    }
                    cx.stop_propagation();
                    return;
                }
                "up" if !mods.modified() => {
                    if count > 0 {
                        self.popup_selected = step_popup_selection(self.popup_selected, count, -1);
                        cx.notify();
                    }
                    cx.stop_propagation();
                    return;
                }
                "tab" if !mods.shift && !primary_mod && !mods.alt => {
                    if count > 0 {
                        self.accept_menu_item(self.popup_selected, true, window, cx);
                        cx.stop_propagation();
                        return;
                    }
                }
                "enter" if !mods.shift && !primary_mod && !mods.alt => {
                    if count > 0 {
                        self.accept_menu_item(self.popup_selected, false, window, cx);
                        cx.stop_propagation();
                        return;
                    }
                }
                "escape" if !mods.modified() => {
                    self.dismiss_active_menu(cx);
                    cx.stop_propagation();
                    return;
                }
                _ => {}
            }
        }

        // 2. Composer-level shortcuts.
        if key == "tab" && mods.shift && !primary_mod && !mods.alt {
            if !self.beginner_mode {
                cx.emit(ComposerEvent::ModeCycle);
            }
            cx.stop_propagation();
            return;
        }
        if is_ctrl_enter {
            self.handle_ctrl_enter(window, cx);
            cx.stop_propagation();
            return;
        }
        if key == "enter" && !mods.shift && !mods.alt && !primary_mod {
            self.submit(window, cx);
            cx.stop_propagation();
            return;
        }
        if (key == "up" || key == "down")
            && !mods.modified()
            && self.recall_shell_history(key == "up", cx)
        {
            cx.stop_propagation();
            return;
        }
        if key == "tab" && !mods.modified() && self.shell_tab(window, cx) {
            cx.stop_propagation();
            return;
        }
        if key == "up" {
            match up_arrow_action(
                !mods.modified(),
                self.input.text(),
                self.queued_steers.len(),
            ) {
                UpArrowAction::RecallQueued => {
                    self.recall_queued(cx);
                    cx.stop_propagation();
                    return;
                }
                UpArrowAction::PassThrough => {}
            }
        }
        // After the queue: with queued messages Up keeps editing the queue, as before.
        if (key == "up" || key == "down")
            && !mods.modified()
            && self.recall_prompt_history(key == "up", cx)
        {
            cx.stop_propagation();
            return;
        }
        if key == "escape" && !mods.modified() {
            // No completion popup is open: let `Esc` bubble to `Shell` so topmost overlays,
            // drawers, toasts, and double-Esc stop follow one unified priority stack.
            return;
        }
        // Ctrl+Shift+V pastes plain text only: no image or file attachments.
        if primary_mod
            && !mods.alt
            && !mods.shift
            && key == "v"
            && self.try_paste_clipboard_attachments(cx)
        {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if key == "backspace"
            && !mods.modified()
            && self.input.is_empty()
            && !self.attachments.is_empty()
        {
            if let Some(removed) = self.attachments.pop_last()
                && let Some(preview) = self.image_previews.remove(&removed.id)
            {
                preview.remove_asset(cx);
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // 3. Standard multi-line text input handling.
        let outcome = self.input.handle_key_down(event, window, cx);
        if outcome.consumed {
            cx.stop_propagation();
        }
        if outcome.text_changed || outcome.selection_changed {
            self.sync_active_menu(outcome.text_changed);
            cx.notify();
        }
    }

    pub(super) fn handle_external_paths_drop(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut added = false;
        for path in paths.paths() {
            if pled_harness_setup::is_setup_file_candidate(path) {
                cx.emit(ComposerEvent::SetupFileDropped(path.to_path_buf()));
                continue;
            }
            match self.attach_path(path) {
                Ok(true) => added = true,
                Ok(false) => {}
                Err(rejection) => cx.emit(ComposerEvent::AttachRejected(rejection)),
            }
        }
        if added {
            self.input.focus(window, cx);
            cx.notify();
        }
    }

    fn try_paste_clipboard_attachments(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(item) = cx.read_from_clipboard() else {
            return false;
        };
        let mut attached = false;
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(gpui_img) => {
                    let composer_img = ComposerImage::from_gpui_image(gpui_img, None);
                    if let Some(id) = self.attachments.push_image(composer_img) {
                        self.image_previews.insert(id, Arc::new(gpui_img.clone()));
                        attached = true;
                    }
                }
                ClipboardEntry::ExternalPaths(ext) => {
                    for path in ext.paths() {
                        match self.attach_path(path) {
                            Ok(true) => attached = true,
                            Ok(false) => {}
                            Err(rejection) => cx.emit(ComposerEvent::AttachRejected(rejection)),
                        }
                    }
                }
                ClipboardEntry::String(_) => {}
            }
        }
        attached
    }

    /// Adds `path` as a chip above the draft (an image as an image).
    ///
    /// Returns `Ok(true)` when added, `Ok(false)` when the chip list is full, or
    /// `Err(rejection)` after emitting [`ComposerEvent::AttachRejected`].
    pub(crate) fn attach_path_chip(
        &mut self,
        path: &Path,
        cx: &mut Context<Self>,
    ) -> Result<bool, AttachRejection> {
        match self.attach_path(path) {
            Ok(true) => {
                cx.notify();
                Ok(true)
            }
            Ok(false) => Ok(false),
            Err(rejection) => {
                cx.emit(ComposerEvent::AttachRejected(rejection.clone()));
                Err(rejection)
            }
        }
    }

    /// Validates and appends `path` to `attachments`.
    ///
    /// Returns `Ok(Some(id))` on success, `Ok(None)` when the chip list is already at
    /// [`MAX_ATTACHMENTS`], or `Err(rejection)` when `path` cannot be read (missing, no
    /// permission, empty image) or — when `local_files` is `false` — violates remote upload
    /// limits (folders, oversized files).
    pub(crate) fn push_validated_path(
        attachments: &mut AttachmentList,
        path: &Path,
        local_files: bool,
    ) -> Result<Option<u64>, AttachRejection> {
        if attachments.len() >= MAX_ATTACHMENTS {
            return Ok(None);
        }
        let Some(id) = attachments.push_path(path) else {
            return Err(AttachRejection::Unreadable {
                name: path_display_name(path),
            });
        };
        let rejection = attachments.get(id).and_then(|chip| {
            match &chip.kind {
                AttachmentKind::File {
                    name,
                    size_bytes: None,
                    is_dir: false,
                    ..
                } => return Some(AttachRejection::Unreadable { name: name.clone() }),
                AttachmentKind::File { .. }
                | AttachmentKind::Image(_)
                | AttachmentKind::Uploaded { .. } => {}
            }
            if local_files {
                None
            } else {
                remote_rejection(chip, attachments.upload_bytes())
            }
        });
        if let Some(rejection) = rejection {
            attachments.remove_by_id(id);
            return Err(rejection);
        }
        Ok(Some(id))
    }

    /// Adds `path` as a chip. `Ok(false)` when the chip list is full; `Err` for a path that
    /// cannot be read or that a remote window cannot send (folders and files over the upload
    /// limit).
    fn attach_path(&mut self, path: &Path) -> Result<bool, AttachRejection> {
        let Some(id) = Self::push_validated_path(&mut self.attachments, path, self.local_files)?
        else {
            return Ok(false);
        };
        let preview = self
            .attachments
            .get(id)
            .and_then(AttachmentChip::as_image)
            .and_then(ComposerImage::to_gpui_image);
        if let Some(handle) = preview {
            self.image_previews.insert(id, handle);
        }
        Ok(true)
    }
}

fn path_display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .map_or_else(|| path.display().to_string(), ToOwned::to_owned)
}

#[cfg(test)]
#[path = "actions_tests.rs"]
mod actions_tests;
