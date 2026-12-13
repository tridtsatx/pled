//! Key and mouse handling (spec §6, §7 and the mockup).

use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use pled_harness_i18n::t;
use pled_harness_types::state::PermissionDecision;
use pled_harness_types::{PermissionRequest, Request, TranscriptKind};

use crate::binding::Action as KeyAction;
use crate::commands;
use crate::keys_palette::toggle_zdr;
use crate::keys_prompt::{
    accept_completion, input_max_scroll, input_view_size, move_popup_selection,
};
use crate::keys_submit::{queue_prompt, run_command_now, submit_prompt};
use crate::nav::{open_rail_overlay, rail_is_hidden};
use crate::state::transcript::{CellKind, PermExplain};
use crate::state::{AppState, ChordKey, Focus, Overlay, PanelTarget, PendingCopy};
use crate::ui::popup::PopupId;

#[cfg(test)]
#[path = "keys_tests.rs"]
mod keys_tests;

pub use pled_harness_app::action::{Action, prompt_batch_action};

pub fn handle_key(state: &mut AppState, key: KeyEvent, now: Instant) -> Vec<Action> {
    // Feed the double-Shift detector on the raw stream — a kitty tap arrives
    // as Press + Release, and the drop below removes the Release (§4.2). The
    // gate folds `Focus::Normal` and the `keys.double_shift` switch in.
    let armed = state.focus == Focus::Normal && state.config.keys.double_shift_enabled();
    let threshold = state.config.keys.double_shift_threshold_ms();
    let hub_fired = state.double_shift.observe(key, now, threshold, armed);

    // REPORT_EVENT_TYPES reports Release and Repeat alongside Press (§4.2).
    // Release is dropped — lifting a key must not re-run its action — while
    // Repeat is fed through on purpose: a held key auto-repeats its action,
    // which is how held arrows auto-scroll and held chars auto-type.
    if matches!(key.kind, KeyEventKind::Release) {
        return vec![];
    }

    let was_dirty = state.dirty;
    state.dirty = true;

    // 1. ctrl+c / ctrl+d (Cyrillic layout letters are mapped to their Latin key).
    let key = normalize_cyrillic_ctrl(key);

    // Read before any other key breaks the double-Esc pair: while its hint
    // is up, ctrl+c means what the hint says — stop all.
    let esc_hint_up = crate::keys_stop::hint_armed(state, now);
    let is_cancel = state.keymap.action_for(key) == Some(KeyAction::Cancel);
    crate::keys_stop::reset_on_other_key(state, key, is_cancel);

    // The second Shift tap — opens the search (§4.2, redesign §3).
    if hub_fired {
        return crate::keys_search::open(state);
    }

    // Any key clears pending chord.
    let pending = state.pending_chord.take();
    if let Some(prev) = pending
        && prev.is_ctrl_char('x')
        && key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(key.code, KeyCode::Char('e'))
        && state.focus == Focus::Normal
    {
        crate::editor::open_editor(state);
        return vec![];
    }

    // ctrl+shift+c: copy the current selection; with no selection the prompt
    // text is what the reader most likely wants on the clipboard. Both paths
    // only stash the text — the event loop performs the copy off-thread.
    if state.keymap.action_for(key) == Some(KeyAction::CopySelection) {
        if state.selection.is_active() && !state.selection.is_empty() {
            state.selection.request_explicit_copy();
        } else if !state.input.is_empty() {
            state.pending_copy = Some(PendingCopy {
                text: state.input.text.clone(),
                auto: false,
            });
        }
        return vec![];
    }
    // ctrl+d quits only from an empty prompt (readline): with a draft it
    // deletes forward on the prompt and never throws the draft away.
    if key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('d')) {
        if !state.input.is_empty() {
            if state.focus == Focus::Normal {
                state.input.delete();
            }
            return vec![];
        }
        state.quit = true;
        return vec![Action::Quit];
    }
    // The menu base owns the keyboard while open (§3.4): `esc` peels a level
    // and `ctrl+c` closes the whole stack — it must not reach the interrupt
    // ladder below. `ctrl+d` above quits from here too, as from any overlay,
    // but only while the prompt draft is empty.
    if matches!(state.focus, Focus::Overlay(Overlay::Menu { .. })) {
        let taken = std::mem::replace(&mut state.focus, Focus::Normal);
        let Focus::Overlay(Overlay::Menu { mut stack, mut ui }) = taken else {
            return vec![];
        };
        let actions = crate::keys_menu::handle_menu_key(state, &mut stack, &mut ui, key);
        if matches!(state.focus, Focus::Normal) && !stack.is_empty() {
            state.focus = Focus::Overlay(Overlay::Menu { stack, ui });
        } else {
            // The menu closed (or gave way to another overlay) without
            // going back to the search: nothing to go back to any more.
            state.search_return = None;
        }
        return actions;
    }
    // The search owns the keyboard the same way: `ctrl+c` closes it.
    if matches!(state.focus, Focus::Overlay(Overlay::Search { .. })) {
        return crate::keys_search::handle_key(state, key);
    }
    if matches!(state.focus, Focus::Overlay(Overlay::HistorySearch { .. })) {
        return crate::keys_history::handle_key(state, key);
    }
    if key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('c')) {
        return crate::keys_stop::on_ctrl_c(state, now, esc_hint_up);
    }

    // 1.5 While an overlay is open, ALL keys go to it (fixes focus leak to input).
    if let Focus::Overlay(_) = state.focus {
        return crate::keys_picker::handle_picker_key(state, key);
    }

    // Readline chord ctrl+x ctrl+e: start chord when ctrl+x arrives with prompt focused.
    if state.focus == Focus::Normal
        && key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(key.code, KeyCode::Char('x'))
    {
        state.pending_chord = Some(ChordKey::ctrl_char('x'));
        return vec![];
    }

    let action = state.keymap.action_for(key);
    log::trace!("key event {key:?} resolved to action {action:?}");

    // Paste image from clipboard via ctrl+alt+v
    if action == Some(KeyAction::PasteImage) {
        return crate::paste::handle_paste_image(state, true, now);
    }

    // ctrl+v / ctrl+shift+v: image when the clipboard holds one, otherwise text.
    // Terminals that translate ctrl+shift+v into a bracketed paste never reach this,
    // and that path already handles both cases.
    if action == Some(KeyAction::PasteClipboard) {
        return crate::paste::handle_paste_clipboard(state, now);
    }

    // 1.9 The search via ctrl+, — double-Shift is the other entry (§4.2).
    if action == Some(KeyAction::Menu) {
        return crate::keys_search::open(state);
    }

    // ctrl+r: the prompt history search.
    if action == Some(KeyAction::HistorySearch) {
        return crate::keys_history::open(state);
    }

    // 1.95 The model picker (alt+p).
    if action == Some(KeyAction::ModelPicker) {
        return crate::commands::open_model_picker(state);
    }

    // 2. Sessions menu via ctrl+p
    if action == Some(KeyAction::SessionPicker) {
        log::debug!("open menu: sessions");
        return crate::keys_menu::open(state, crate::ui::menu::MenuId::Sessions);
    }

    // 3. Shift+Tab (or alt+m, for terminals that never deliver a shifted Tab):
    //    cycle permission mode; plain Tab: autocomplete slash command / @ / bash.
    //    Overlays route their keys before this point (the model picker's Tab and
    //    shift+Tab step its scope).
    if action == Some(KeyAction::CycleMode) {
        let next_mode = state.mode().next();
        return vec![Action::Send(Request::SetMode { mode: next_mode })];
    }

    // Alt+Z: session ZDR toggle (no-op unless `zdr = "session"`).
    if action == Some(KeyAction::ToggleZdr) {
        return toggle_zdr(state);
    }

    // Alt+L: the notice lock. The switch lives in the daemon — the queue it
    // guards is the daemon's injection queue — so the key sends a request and
    // waits for `Event::NoticeLockChanged` to say what happened. Flipping a
    // local flag here would draw a badge for a lock that holds nothing.
    if action == Some(KeyAction::ToggleLock) {
        let on = !state.notice_lock.locked();
        log::debug!("notice lock: asking for {}", if on { "on" } else { "off" });
        return vec![Action::Send(Request::SetNoticeLock { enabled: on })];
    }
    if key.code == KeyCode::Tab && !key.modifiers.contains(KeyModifiers::SHIFT) {
        if let Some(popup) = crate::ui::popup::resolve_current(state)
            && let Some(accepted) = popup.accepted()
        {
            accept_completion(state, accepted);
        }
        return vec![];
    }

    // 4. Escape: peel layers one by one
    if action == Some(KeyAction::Cancel) {
        if let Some(popup) = crate::ui::popup::resolve_current(state) {
            match popup.id() {
                PopupId::At => {
                    state.input.at_closed = true;
                    return vec![];
                }
                PopupId::Bash => {
                    state.input.bash_complete_closed = true;
                    return vec![];
                }
                // A reading, not a chooser: Escape closes the page and there is
                // nothing underneath to peel back to.
                PopupId::Analyze | PopupId::Settings | PopupId::ModelPalette => {
                    state.focus = Focus::Normal;
                    state.dirty = true;
                    return vec![];
                }
                // Unreachable — the search takes its keys before this — but
                // the match stays exhaustive.
                PopupId::Search | PopupId::HistorySearch => {}
                PopupId::Slash
                | PopupId::PromptQueue
                | PopupId::Menu
                | PopupId::EffortPicker
                | PopupId::ModePicker
                | PopupId::QuestionPicker
                | PopupId::ThemePicker
                | PopupId::RailOverlay => {}
            }
        }
        if state.config.ui.vim && state.focus == Focus::Normal {
            // Vim owns esc on the prompt (insert → normal, drop a pending
            // count); a mouse selection is not the prompt's and clears on any
            // esc. A panel left open under vim's normal mode is closed by the
            // layer ladder — and esc still does vim's part, dropping a pending
            // count or operator. Past all of that, esc is the stop ladder's.
            let had_selection = state.selection.is_active();
            state.selection.clear();
            if state.vim.mode == crate::state::VimMode::Normal {
                if state.panel.target.is_some() {
                    state.vim.pending.clear();
                    state.vim.count = None;
                    return handle_esc(state);
                }
                if !had_selection && state.vim.pending.is_empty() && state.vim.count.is_none() {
                    return crate::keys_stop::on_unpeeled_esc(state, key, now);
                }
            }
        } else if nothing_to_peel(state) {
            return crate::keys_stop::on_unpeeled_esc(state, key, now);
        } else {
            return handle_esc(state);
        }
    }

    // 5. Follow shortcut: alt+b
    if action == Some(KeyAction::FollowAgent) {
        return handle_follow(state);
    }

    // 5.1 Direct agent selection: alt+1..9
    if let Some(agent_idx) = match action {
        Some(KeyAction::SelectAgent1) => Some(0),
        Some(KeyAction::SelectAgent2) => Some(1),
        Some(KeyAction::SelectAgent3) => Some(2),
        Some(KeyAction::SelectAgent4) => Some(3),
        Some(KeyAction::SelectAgent5) => Some(4),
        Some(KeyAction::SelectAgent6) => Some(5),
        Some(KeyAction::SelectAgent7) => Some(6),
        Some(KeyAction::SelectAgent8) => Some(7),
        Some(KeyAction::SelectAgent9) => Some(8),
        _ => None,
    } {
        let agents = selectable_agents(state);
        if let Some(id) = agents.get(agent_idx).cloned() {
            return select_agent_by_id(state, &id);
        } else {
            state.dirty = was_dirty;
            return vec![];
        }
    }

    // 5.2 Direct session slot switching: ctrl+alt+1..9
    if let Some(slot_idx) = match action {
        Some(KeyAction::SelectSession1) => Some(0),
        Some(KeyAction::SelectSession2) => Some(1),
        Some(KeyAction::SelectSession3) => Some(2),
        Some(KeyAction::SelectSession4) => Some(3),
        Some(KeyAction::SelectSession5) => Some(4),
        Some(KeyAction::SelectSession6) => Some(5),
        Some(KeyAction::SelectSession7) => Some(6),
        Some(KeyAction::SelectSession8) => Some(7),
        Some(KeyAction::SelectSession9) => Some(8),
        _ => None,
    } {
        return switch_to_session_slot(state, slot_idx);
    }

    // 5.5 Files overlay: alt+f
    if action == Some(KeyAction::FilesOverlay) {
        log::debug!("open overlay: Files");
        return crate::keys_menu::open(state, crate::ui::menu::MenuId::Files);
    }

    // 5.6 Plan & agents overlay. Below 80 columns the rail is not drawn at all
    // (spec §8), so this overlay is the only way to reach the plan and the agent
    // list there; above that width it is a shortcut to the same content.
    if action == Some(KeyAction::RailOverlay) {
        open_rail_overlay(state);
        state.dirty = true;
        return vec![];
    }

    // 6. Navigation: alt+down/ctrl+j (next agent/task), alt+up/ctrl+k (prev agent/task)
    // With the rail hidden there is nothing on screen to move a selection through,
    // so agent navigation opens the overlay that holds it instead.
    if action == Some(KeyAction::NextAgent) {
        if rail_is_hidden(state) {
            open_rail_overlay(state);
            state.dirty = true;
            return vec![];
        }
        return handle_navigate_down(state);
    }
    if action == Some(KeyAction::PrevAgent) {
        if rail_is_hidden(state) {
            open_rail_overlay(state);
            state.dirty = true;
            return vec![];
        }
        return handle_navigate_up(state);
    }

    // 7. Scrolling: PgUp, PgDn, Home, End
    if let Some(
        scroll_act @ (KeyAction::ScrollUp
        | KeyAction::ScrollDown
        | KeyAction::ScrollTop
        | KeyAction::ScrollBottom),
    ) = action
    {
        return handle_scroll(state, scroll_act);
    }

    // 7.5 ctrl+o — expand the newest tool cell whose body hides lines, or
    // collapse it back. A click does the same for the cell under the pointer.
    if action == Some(KeyAction::ExpandOutput) {
        let transcript = if state.agent_replaces_dialog() {
            &mut state.panel.agent_transcript
        } else {
            &mut state.transcript
        };
        if transcript.toggle_last_expandable() {
            state.dirty = true;
        }
        return vec![];
    }

    // 8. Interactive permission prompt when input is empty: y / a / n / e
    if state.input.is_empty()
        && let Some(pending_req) = find_pending_permission(state)
    {
        // 'e' asks the daemon's detached explainer about the live request.
        // It never resolves the permission, so the verdict keys below stay
        // armed while the answer is in flight — the prompt flips to
        // "explain requested…" immediately for feedback.
        if key.code == KeyCode::Char('e') {
            let explain = PermExplain::Requested;
            state.transcript.set_perm_explain(&pending_req.id, &explain);
            state
                .panel
                .agent_transcript
                .set_perm_explain(&pending_req.id, &explain);
            return vec![Action::Send(Request::ExplainPermission {
                permission: pending_req.id,
            })];
        }
        let decision = match key.code {
            KeyCode::Char('y') => Some(PermissionDecision::AllowOnce),
            KeyCode::Char('a') => Some(PermissionDecision::AllowSession),
            KeyCode::Char('n') => Some(PermissionDecision::Deny),
            _ => None,
        };
        if let Some(decision) = decision {
            return vec![Action::Send(Request::PermissionReply {
                permission: pending_req.id,
                decision,
                // 'n' with no comment: a plain user refusal.
                reason: None,
            })];
        }
    }

    // 8.5 Vim mode handling on normal prompt
    if state.config.ui.vim && state.focus == Focus::Normal {
        match crate::state::vim::handle(&mut state.vim, &mut state.core.session.input, key) {
            crate::state::vim::VimEffect::Consumed => {
                // Vim moves/edits write `input.cursor` directly, bypassing
                // the InputState methods that reset the sticky goal column.
                state.input.vert_goal = None;
                return vec![];
            }
            crate::state::vim::VimEffect::Submit => return submit_prompt(state, now),
            crate::state::vim::VimEffect::PassThrough => {}
        }
    }

    // 9. Single keys in empty prompt: '.', 's', 'k'
    if state.input.is_empty() && (!state.config.ui.vim || state.focus != Focus::Normal) {
        if action == Some(KeyAction::BgList) {
            return crate::keys_menu::open(state, crate::ui::menu::MenuId::Background);
        }
        if action == Some(KeyAction::Help) {
            return crate::keys_menu::open(state, crate::ui::menu::MenuId::Help);
        }
        if action == Some(KeyAction::StopAgent)
            && let Focus::Panel {
                target: PanelTarget::Agent(ref id),
                ..
            } = state.focus
        {
            return vec![Action::Send(Request::StopAgent { agent: id.clone() })];
        }
        if action == Some(KeyAction::KillTask)
            && let Focus::Panel {
                target: PanelTarget::Task(ref id),
                ..
            } = state.focus
        {
            return vec![Action::Send(Request::KillTask { task: id.clone() })];
        }
    }

    // 9.5 Prompt queue manipulation actions
    if action == Some(KeyAction::RemoveQueued) {
        if state.input.queue_pop_back().is_some() {
            state.dirty = true;
        }
        return vec![];
    }
    if action == Some(KeyAction::ClearQueue) {
        if !state.input.prompt_queue.is_empty() {
            state.input.queue_clear();
            state.dirty = true;
        }
        return vec![];
    }
    if action == Some(KeyAction::SubmitNow) {
        if let Some(actions) = run_command_now(state, now) {
            return actions;
        }
        if state.turn_boundary_pending || state.user_msgs_in_flight > 0 {
            if state.input.is_empty() {
                return vec![];
            }
            return queue_prompt(state, now);
        }
        if state.input.is_empty() {
            return submit_prompt(state, now);
        }
        if !state.turn_active {
            return submit_prompt(state, now);
        }
        // Push the running turn out to a background agent first, so it keeps
        // working on its own transcript, then start the new message on the main
        // agent that takes its place. Nothing in flight is discarded.
        let Some(text) = state.take_prompt(now) else {
            return vec![];
        };
        state.pasted_images.mark_submitted(&text);
        return vec![Action::SendSequence {
            requests: vec![
                Request::DetachTurn,
                Request::UserMessage {
                    text,
                    images: Vec::new(),
                    message_id: None,
                    attachments: Vec::new(),
                },
            ],
        }];
    }

    // 10. Enter key
    if action == Some(KeyAction::Newline) {
        state.input.insert_char('\n');
        return vec![];
    }

    if action == Some(KeyAction::Submit) {
        if let Some(popup) = crate::ui::popup::resolve_current(state) {
            if popup.id() == PopupId::At
                && let Some(accepted) = popup.accepted()
            {
                accept_completion(state, accepted);
                return vec![];
            }
            if popup.id() == PopupId::Slash {
                let query = state.input.text.strip_prefix('/').unwrap_or("");
                if commands::find_command(query).is_none()
                    && let Some(accepted) = popup.accepted()
                {
                    accept_completion(state, accepted);
                    return vec![];
                }
            }
        }

        if !state.input.is_empty() {
            if let Some(actions) = run_command_now(state, now) {
                return actions;
            }
            if state.turn_active || state.turn_boundary_pending || state.user_msgs_in_flight > 0 {
                return queue_prompt(state, now);
            }
            return submit_prompt(state, now);
        }

        if !state.turn_active
            && !state.turn_boundary_pending
            && state.user_msgs_in_flight == 0
            && state.has_retry_request()
        {
            return submit_prompt(state, now);
        }

        if !state.turn_active
            && !state.turn_boundary_pending
            && state.user_msgs_in_flight == 0
            && !state.input.prompt_queue.is_empty()
            && let Some(req) = state.drain_prompt_queue()
        {
            return vec![Action::Send(req)];
        }

        // Enter with empty prompt: open selection in panel
        match &state.focus {
            Focus::SelectAgent { index } => {
                let agents = selectable_agents(state);
                if let Some(id) = agents.get(*index).cloned() {
                    return select_agent_by_id(state, &id);
                }
            }
            Focus::Overlay(Overlay::EffortPicker { index }) => {
                if let Some(effort) = pled_harness_types::model::Effort::ALL.get(*index) {
                    let eff = *effort;
                    // Greyed levels are unselectable: refuse and keep the
                    // picker open (spec §6).
                    if !state.effort_supported(eff) {
                        state.push_notice_with_level(
                            pled_harness_types::ToastLevel::Warn,
                            t!("app-cmd-effort-unsupported", effort = eff.to_string()),
                        );
                        return vec![];
                    }
                    log::debug!("close overlay: EffortPicker");
                    state.focus = Focus::Normal;
                    return vec![Action::Send(Request::SetEffort { effort: eff })];
                }
            }
            Focus::Normal
            | Focus::Panel { .. }
            | Focus::Overlay(
                Overlay::ModePicker { .. }
                | Overlay::QuestionPicker
                | Overlay::RailOverlay { .. }
                | Overlay::ThemePicker { .. }
                // A reading has no selection to confirm, and the settings page
                // and the model palette handle their own keys; Enter does
                // nothing here.
                | Overlay::Analyze { .. }
                | Overlay::Settings { .. }
                | Overlay::ModelPalette { .. }
                // Unreachable — an open menu or search intercepts Enter
                // earlier — but the match stays exhaustive.
                | Overlay::Menu { .. }
                | Overlay::Search { .. }
                | Overlay::HistorySearch { .. },
            ) => {}
        }
        return vec![];
    }

    // 10.9 Shift+Up/Down scroll the multi-line prompt itself (spec §4); plain
    // arrows below still drive history and popups.
    if state.focus == Focus::Normal && key.modifiers.contains(KeyModifiers::SHIFT) {
        match key.code {
            KeyCode::Up => {
                state.input.input_scroll = state.input.input_scroll.saturating_sub(1);
                return vec![];
            }
            KeyCode::Down => {
                let max = input_max_scroll(state);
                state.input.input_scroll = (state.input.input_scroll + 1).min(max);
                return vec![];
            }
            _ => {}
        }
    }

    // 10.95 Readline-style prompt editing on modifier chords: word jumps,
    // whole-input boundaries, logical-line delete. These resolve before the
    // plain-arrow handlers below — ctrl+arrow shares the Up/Down/Left/Right
    // key codes with history browsing and single-step movement.
    if action == Some(KeyAction::MoveWordLeft) {
        state.input.move_word_left();
        return vec![];
    }
    if action == Some(KeyAction::MoveWordRight) {
        state.input.move_word_right();
        return vec![];
    }
    if action == Some(KeyAction::MoveStart) {
        state.input.move_to_start();
        return vec![];
    }
    if action == Some(KeyAction::MoveEnd) {
        state.input.move_to_end();
        return vec![];
    }
    if action == Some(KeyAction::DeleteLine) {
        state.input.delete_line();
        return vec![];
    }

    // 11. Up / Down arrows for history / slash popup / @ popup / bash completion
    if key.code == KeyCode::Up {
        if move_popup_selection(state, -1) {
            return vec![];
        }
        if state.input.text.starts_with('!') {
            state.input.bash_history_up();
            return vec![];
        }
        if !(state.input.text.starts_with('/') && !state.input.text.contains(' ')) {
            if state.input.is_empty() || state.input.history_index.is_some() {
                state.input.history_up();
            } else {
                let (input_w, _) = input_view_size(state);
                if !state.input.move_up(input_w) {
                    state.input.history_up();
                }
            }
        }
        return vec![];
    }
    if key.code == KeyCode::Down {
        if move_popup_selection(state, 1) {
            return vec![];
        }
        if state.input.text.starts_with('!') {
            state.input.bash_history_down();
            return vec![];
        }
        if !(state.input.text.starts_with('/') && !state.input.text.contains(' ')) {
            if state.input.history_index.is_some() {
                state.input.history_down();
            } else if !state.input.is_empty() {
                let (input_w, _) = input_view_size(state);
                state.input.move_down(input_w);
            }
        }
        return vec![];
    }

    // 12. Standard editing bindings
    if action == Some(KeyAction::ClearInput) {
        state.input.text.clear();
        state.input.cursor = 0;
        state.input.vert_goal = None;
        return vec![];
    }

    if action == Some(KeyAction::DeleteWordBack) {
        state.input.delete_word();
        return vec![];
    }

    if action == Some(KeyAction::DeleteWordForward) {
        state.input.delete_word_forward();
        return vec![];
    }

    match key.code {
        KeyCode::Left => state.input.move_left(),
        KeyCode::Right => state.input.move_right(),
        KeyCode::Backspace => state.input.backspace(),
        KeyCode::Delete => state.input.delete(),
        KeyCode::Char(c) => state.input.insert_char(c),
        _ => {}
    }

    crate::paste::cleanup_unreferenced_images(state);

    vec![]
}

pub use crate::nav::{
    handle_esc, handle_follow, handle_navigate_down, handle_navigate_up, handle_scroll,
    normalize_cyrillic_ctrl, select_agent_at_index, select_agent_by_id, selectable_agents,
    switch_to_session_slot,
};

fn find_pending_permission(state: &AppState) -> Option<PermissionRequest> {
    state.transcript.cells.iter().find_map(|c| {
        if let CellKind::Item(TranscriptKind::Permission(ref req)) = c.kind {
            Some(req.clone())
        } else {
            None
        }
    })
}

pub use crate::mouse::handle_mouse;

/// Whether Esc has no layer left to peel (`nav::handle_esc`): the prompt has
/// the focus, no panel or diff is open and nothing is selected.
fn nothing_to_peel(state: &AppState) -> bool {
    state.focus == Focus::Normal
        && state.panel.target.is_none()
        && state.panel.diff.is_none()
        && !state.selection.is_active()
}
