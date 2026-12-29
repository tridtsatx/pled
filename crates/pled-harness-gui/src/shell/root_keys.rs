//! Keyboard shortcuts of the conversation: clear, find, go to a message, retry, session
//! switching, transcript navigation, copy last reply and UI zoom.

use gpui::prelude::*;
use gpui::{ClipboardItem, Context, Div, Stateful, Window};
use pled_harness_i18n::t;
use pled_harness_types::ToastLevel;

use crate::theme::{Theme, ZOOM_DEFAULT, step_zoom};

use super::keymap::{
    ClearChat, CopyLastReply, FindInTranscript, GoToMessage, NextOwnMessage, NextSession,
    OpenPromptHistory, PrevOwnMessage, PrevSession, RetryTurn, SwitchSlot1, SwitchSlot2,
    SwitchSlot3, SwitchSlot4, SwitchSlot5, SwitchSlot6, SwitchSlot7, SwitchSlot8, SwitchSlot9,
    TranscriptBottom, TranscriptTop, ZoomIn, ZoomOut, ZoomReset,
};
use super::layout::ActiveView;
use super::message_jump::{MessageJump, MessageJumpEvent};
use super::overlays::build_session_entries;
use super::root::Shell;
use super::session_nav::{sidebar_order, slot_session, step_session};

impl Shell {
    /// Registers the conversation shortcuts' handlers on the root element.
    pub(super) fn with_conversation_actions(
        root: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        root.on_action(cx.listener(|this, _: &ClearChat, _, cx| this.clear_chat(cx)))
            .on_action(cx.listener(|this, _: &FindInTranscript, window, cx| {
                this.find_in_transcript(window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToMessage, window, cx| {
                this.go_to_message(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenPromptHistory, window, cx| {
                if this.chat_visible() {
                    this.open_prompt_history(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &RetryTurn, _, cx| this.retry_turn(cx)))
            .on_action(cx.listener(|this, _: &NextSession, window, cx| {
                this.step_session_by(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PrevSession, window, cx| {
                this.step_session_by(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PrevOwnMessage, _, cx| this.jump_own(false, cx)))
            .on_action(cx.listener(|this, _: &NextOwnMessage, _, cx| this.jump_own(true, cx)))
            .on_action(cx.listener(|this, _: &TranscriptTop, _, cx| {
                if this.chat_visible() {
                    this.transcript.update(cx, |t, cx| t.scroll_to_top(cx));
                }
            }))
            .on_action(cx.listener(|this, _: &TranscriptBottom, _, cx| {
                if this.chat_visible() {
                    this.transcript.update(cx, |t, cx| t.scroll_to_bottom(cx));
                }
            }))
            .on_action(cx.listener(|this, _: &CopyLastReply, _, cx| this.copy_last_reply(cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom(Some(1), cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom(Some(-1), cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| this.zoom(None, cx)))
            .on_action(cx.listener(|this, _: &SwitchSlot1, window, cx| {
                this.switch_slot(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot2, window, cx| {
                this.switch_slot(2, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot3, window, cx| {
                this.switch_slot(3, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot4, window, cx| {
                this.switch_slot(4, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot5, window, cx| {
                this.switch_slot(5, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot6, window, cx| {
                this.switch_slot(6, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot7, window, cx| {
                this.switch_slot(7, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot8, window, cx| {
                this.switch_slot(8, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchSlot9, window, cx| {
                this.switch_slot(9, window, cx);
            }))
    }

    /// The conversation is what is on screen: no settings page, first run or overlay over it.
    fn chat_visible(&self) -> bool {
        self.active_view == ActiveView::Chat && self.first_run.is_none() && self.overlay.is_none()
    }

    fn clear_chat(&mut self, cx: &mut Context<Self>) {
        if self.chat_visible() {
            self.app.update(cx, |app, cx| app.clear_context(cx));
        }
    }

    fn find_in_transcript(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat_visible() {
            self.transcript.update(cx, |t, cx| t.open_find(window, cx));
        } else {
            // Not over the chat: let a page that handles Ctrl+F itself (Settings) see it.
            cx.propagate();
        }
    }

    fn go_to_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.chat_visible() || self.message_jump.is_some() {
            return;
        }
        let messages = self.transcript.read(cx).own_message_list();
        if messages.is_empty() {
            self.app.update(cx, |app, cx| {
                app.show_toast(ToastLevel::Info, &t!("shell-toast-no-own-messages"), cx);
            });
            return;
        }
        let jump = cx.new(|cx| MessageJump::new(messages, window, cx));
        let sub = cx.subscribe_in(
            &jump,
            window,
            |this, _, ev: &MessageJumpEvent, _window, cx| match ev {
                MessageJumpEvent::Jump(ix) => {
                    this.transcript.update(cx, |t, cx| t.jump_to_entry(*ix, cx));
                }
                MessageJumpEvent::Closed => {
                    this.message_jump = None;
                    this.message_jump_sub = None;
                    cx.notify();
                }
            },
        );
        self.message_jump = Some(jump);
        self.message_jump_sub = Some(sub);
        cx.notify();
    }

    /// `Ctrl+R`: sends the last message of yours again. Only between turns and with an empty
    /// queue — while a turn runs a retry would either interrupt it or queue behind it, and
    /// queued messages must keep the order they were typed in. Text only: attachments of the
    /// original message are not re-sent.
    fn retry_turn(&mut self, cx: &mut Context<Self>) {
        if !self.chat_visible() {
            return;
        }
        let (busy, queued) = {
            let app = self.app.read(cx);
            (
                app.core.session.turn_active || app.core.is_running_bash(),
                !app.core.session.input.prompt_queue.is_empty(),
            )
        };
        let note = if busy {
            Some(t!("shell-toast-retry-wait-turn"))
        } else if queued {
            Some(t!("shell-toast-retry-queued"))
        } else {
            None
        };
        if let Some(note) = note {
            self.app
                .update(cx, |app, cx| app.show_toast(ToastLevel::Info, &note, cx));
            return;
        }
        let last = self.transcript.read(cx).own_message_list().pop();
        match last {
            Some((_, _, text)) if !text.trim().is_empty() => {
                self.app
                    .update(cx, |app, cx| app.submit_prompt(text, Vec::new(), false, cx));
            }
            Some(_) | None => self.app.update(cx, |app, cx| {
                app.show_toast(ToastLevel::Info, &t!("shell-toast-nothing-to-retry"), cx);
            }),
        }
    }

    fn step_session_by(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.is_some() || self.first_run.is_some() {
            return;
        }
        let target = {
            let app = self.app.read(cx);
            let order = sidebar_order(&build_session_entries(app), &self.pinned_projects);
            let current = app.core.session.meta.as_ref().map(|m| m.id.clone());
            step_session(&order, current.as_ref(), delta).cloned()
        };
        self.switch_to(target, window, cx);
    }

    fn switch_slot(&mut self, slot: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.is_some() || self.first_run.is_some() {
            return;
        }
        let target = {
            let app = self.app.read(cx);
            let order = sidebar_order(&build_session_entries(app), &self.pinned_projects);
            slot_session(&order, slot).cloned()
        };
        self.switch_to(target, window, cx);
    }

    fn switch_to(
        &mut self,
        target: Option<pled_harness_types::SessionId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = target else { return };
        let is_current = self
            .app
            .read(cx)
            .core
            .session
            .meta
            .as_ref()
            .is_some_and(|m| m.id == id);
        if is_current {
            return;
        }
        self.drawer = None;
        if self.active_view != ActiveView::Chat {
            self.close_full_view(window, cx);
        }
        self.app.update(cx, |app, cx| app.switch_session(id, cx));
        cx.notify();
    }

    fn jump_own(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.chat_visible() {
            self.transcript
                .update(cx, |t, cx| t.jump_own_message(forward, cx));
        }
    }

    fn copy_last_reply(&mut self, cx: &mut Context<Self>) {
        if !self.chat_visible() {
            return;
        }
        match self.transcript.read(cx).last_reply_text() {
            Some(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.app.update(cx, |app, cx| {
                    app.show_toast(
                        ToastLevel::Success,
                        &t!("shell-toast-copied-last-reply"),
                        cx,
                    );
                });
            }
            None => self.app.update(cx, |app, cx| {
                app.show_toast(ToastLevel::Info, &t!("shell-toast-no-reply-to-copy"), cx);
            }),
        }
    }

    /// `Ctrl+=` / `Ctrl+-` step the UI zoom (`Some(±1)`), `Ctrl+0` resets it (`None`).
    fn zoom(&mut self, step: Option<i32>, cx: &mut Context<Self>) {
        let current = Theme::zoom_percent(cx);
        let next = step.map_or(ZOOM_DEFAULT, |dir| step_zoom(current, dir));
        if next == current {
            return;
        }
        Theme::set_zoom(next, cx);
        self.app.update(cx, |app, _| app.persist_ui_zoom(next));
        self.transcript.update(cx, |t, cx| t.remeasure(cx));
        cx.notify();
    }
}
