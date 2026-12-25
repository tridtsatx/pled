//! The chat screen: header with safety badge, history paging, rows list, and composer.

use std::collections::HashSet;

use gpui::{
    Autocapitalize, Context, Entity, FollowMode, ListAlignment, ListScrollEvent, ListState, Window,
    div, list, prelude::*, px,
};
use pled_harness_types::{
    Event, PermissionDecision, PermissionId, QuestionAnswer, QuestionId, SessionId, SessionSnapshot,
};

use crate::app::Root;
use crate::chat::{ChatModel, HISTORY_PAGE_SIZE, RowKey};
use crate::hosts::safety_badge;
use crate::list_patch::{Patch, diff};

use super::sessions::badge_color;
use super::text_field::{FieldConfig, TextField, field};
use super::theme;
use super::widgets::{Tone, button, dot};

/// Events kept while a session is still loading; a longer wait asks for a fresh snapshot.
const EARLY_EVENTS: usize = 2_000;
/// Rows drawn beyond the visible ones, so a fling does not show blanks.
const OVERDRAW: f32 = 400.;

pub struct ChatView {
    /// Shown until the daemon's session header arrives.
    pub title: String,
    /// Which open request this screen waits for (older replies are stale).
    pub token: u64,
    pub session: Option<SessionId>,
    pub model: Option<ChatModel>,
    pub list_state: ListState,
    pub signature: Vec<(RowKey, u64)>,
    pub composer: Entity<TextField>,
    /// Rows the user opened (long messages, tool output, attachment badges).
    pub expanded: HashSet<RowKey>,
    pub banner: Option<String>,
    /// The question the composer's next Send answers (free text) instead of messaging the agent.
    pub typing: Option<QuestionId>,
    /// The user scrolled away from the newest row.
    pub behind_tail: bool,
    /// Events that arrived before the snapshot, in order.
    early: Vec<(Option<SessionId>, u64, Event)>,
    early_lost: bool,
}

impl ChatView {
    pub fn new(cx: &mut Context<Root>) -> Self {
        let list_state = ListState::new(0, ListAlignment::Bottom, px(OVERDRAW));
        list_state.set_follow_mode(FollowMode::Tail);
        let weak = cx.weak_entity();
        list_state.set_scroll_handler(move |event: &ListScrollEvent, _, cx| {
            if let Some(root) = weak.upgrade() {
                root.update(cx, |root, cx| {
                    let behind = !event.is_following_tail && event.is_scrolled;
                    if root.chat.behind_tail != behind {
                        root.chat.behind_tail = behind;
                        cx.notify();
                    }
                });
            }
        });
        Self {
            title: String::new(),
            token: 0,
            session: None,
            model: None,
            list_state,
            signature: Vec::new(),
            composer: field(
                FieldConfig {
                    placeholder: "Message",
                    wrap: true,
                    max_lines: 6,
                    newlines: true,
                    autocorrect: true,
                    capitalize: Autocapitalize::Sentences,
                },
                cx,
            ),
            expanded: HashSet::new(),
            banner: None,
            typing: None,
            behind_tail: false,
            early: Vec::new(),
            early_lost: false,
        }
    }

    /// Starts waiting for the session `token` names.
    pub(super) fn begin(&mut self, title: String, token: u64, session: Option<SessionId>) {
        self.title = title;
        self.token = token;
        self.session = session;
        self.model = None;
        self.banner = None;
        self.typing = None;
        self.behind_tail = false;
        self.expanded.clear();
        self.early.clear();
        self.early_lost = false;
        self.signature.clear();
        self.list_state.reset(0);
        self.list_state.set_follow_mode(FollowMode::Tail);
    }

    /// Leaves the session: nothing of it stays in memory.
    pub fn close(&mut self) {
        self.begin(String::new(), self.token, None);
    }

    /// The snapshot of the session being opened: builds the model and replays what came early.
    /// Returns whether events were lost while waiting (the caller asks for a fresh snapshot).
    pub fn loaded(&mut self, snapshot: SessionSnapshot) -> bool {
        self.session = Some(snapshot.meta.id.clone());
        let mut model = ChatModel::new(snapshot);
        for (session, seq, event) in self.early.drain(..) {
            if session == self.session {
                model.apply_at(seq, event);
            }
        }
        self.model = Some(model);
        std::mem::take(&mut self.early_lost)
    }

    pub fn refresh(&mut self, snapshot: SessionSnapshot) -> bool {
        if self.session.as_ref() == Some(&snapshot.meta.id) {
            if let Some(model) = &mut self.model {
                return model.refresh(snapshot);
            }
            self.early_lost = true;
        }
        false
    }

    /// A session event: applied now, or kept until the snapshot is in.
    pub fn event(&mut self, session: Option<SessionId>, seq: u64, event: Event) {
        let is_global_model = matches!(event, Event::ModelsUpdated { .. });
        match &mut self.model {
            Some(model) => {
                if is_global_model || session == self.session {
                    model.apply_at(seq, event);
                }
            }
            None if self.early.len() < EARLY_EVENTS => self.early.push((session, seq, event)),
            None => self.early_lost = true,
        }
    }

    /// Tells the list what changed since the last frame.
    pub fn sync(&mut self) {
        // The question the composer was answering is gone (answered elsewhere, or the session).
        if let Some(question) = &self.typing
            && self
                .model
                .as_ref()
                .is_some_and(|model| !model.is_asking(question))
        {
            self.typing = None;
        }
        let signature = self
            .model
            .as_ref()
            .map(ChatModel::signature)
            .unwrap_or_default();
        match diff(&self.signature, &signature) {
            Patch::Noop => {}
            Patch::Reset(count) => {
                self.list_state.reset(count);
                self.list_state.set_follow_mode(FollowMode::Tail);
            }
            Patch::Remeasure(range) => self.list_state.remeasure_items(range),
            Patch::Splice { old, new_count } => self.list_state.splice(old, new_count),
        }
        self.signature = signature;
    }
}

impl Root {
    pub(crate) fn toggle_open(&mut self, key: RowKey, cx: &mut Context<Self>) {
        if !self.chat.expanded.remove(&key) {
            self.chat.expanded.insert(key.clone());
        }
        if let Some(ix) = self.chat.signature.iter().position(|(row, _)| *row == key) {
            self.chat.list_state.remeasure_items(ix..ix + 1);
        }
        cx.notify();
    }

    pub(crate) fn load_older_history(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(model) = &mut self.chat.model else {
            return;
        };
        if !model.has_more_history() || model.loading_history() {
            return;
        }
        let before_seq = model.oldest_seq();
        model.set_loading_history(true);
        self.net.get_history(
            client,
            self.chat.session.clone(),
            before_seq,
            HISTORY_PAGE_SIZE,
        );
        cx.notify();
    }

    pub(crate) fn send_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.chat.composer.read(cx).text().trim().to_string();
        let Some(client) = self.client.clone() else {
            return;
        };
        if text.is_empty() || self.chat.model.is_none() {
            return;
        }
        self.chat.banner = None;
        self.chat
            .composer
            .update(cx, |composer, cx| composer.set_text("", window, cx));
        if let Some(question) = self.chat.typing.take() {
            self.answer_question(question, QuestionAnswer::typed(text), cx);
            return;
        }
        self.chat.list_state.set_follow_mode(FollowMode::Tail);
        self.net.send(client, text);
        cx.notify();
    }

    /// "Type an answer" on a question card: the composer's next Send answers it.
    pub(crate) fn type_answer(
        &mut self,
        question: QuestionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chat.typing = Some(question);
        let composer = self.chat.composer.clone();
        composer.update(cx, |composer, cx| composer.focus(window, cx));
        cx.notify();
    }

    /// A tap on an option of a multi-select question.
    pub(crate) fn pick_option(
        &mut self,
        question: &QuestionId,
        option: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(model) = &mut self.chat.model {
            model.toggle_pick(question, option);
        }
        cx.notify();
    }

    pub(crate) fn stop_turn(&mut self, cx: &mut Context<Self>) {
        if let Some(client) = self.client.clone() {
            self.net.interrupt(client);
        }
        cx.notify();
    }

    pub(crate) fn answer_permission(
        &mut self,
        permission: PermissionId,
        decision: PermissionDecision,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else {
            return;
        };
        if let Some(model) = &mut self.chat.model {
            model.set_answering(&permission, true);
        }
        self.chat.sync();
        self.net.answer_permission(client, permission, decision);
        cx.notify();
    }

    pub(crate) fn answer_question(
        &mut self,
        question: QuestionId,
        answer: QuestionAnswer,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else {
            return;
        };
        if let Some(model) = &mut self.chat.model {
            model.set_question_answering(&question, true);
        }
        self.chat.sync();
        self.net.answer_question(client, question, answer);
        cx.notify();
    }

    pub(crate) fn jump_to_tail(&mut self, cx: &mut Context<Self>) {
        self.chat.list_state.set_follow_mode(FollowMode::Tail);
        self.chat.list_state.scroll_to_end();
        self.chat.behind_tail = false;
        cx.notify();
    }

    pub(crate) fn render_chat(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (title, model_label) = match &self.chat.model {
            Some(model) => (model.meta().title(), model.meta().model.to_string()),
            None => (self.chat.title.clone(), String::new()),
        };
        let (status, tone) = self.conn_label();
        let badge = safety_badge(self.active_host());
        let badge_col = badge_color(badge.tone);
        let running = self.chat.model.as_ref().is_some_and(ChatModel::turn_active);
        let loading = self.chat.model.is_none();
        let has_more_history = self
            .chat
            .model
            .as_ref()
            .is_some_and(ChatModel::has_more_history);
        let loading_history = self
            .chat
            .model
            .as_ref()
            .is_some_and(ChatModel::loading_history);
        let has_text = !self.chat.composer.read(cx).text().trim().is_empty();
        let banner = self.chat.banner.clone();
        let behind = self.chat.behind_tail;

        let header = div()
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(4.))
            .py(px(4.))
            .border_b_1()
            .border_color(theme::line())
            .child(
                button("chat-back", "‹", Tone::Quiet, true)
                    .w(px(theme::TOUCH))
                    .px(px(0.))
                    .text_size(px(28.))
                    .on_click(cx.listener(|this, _, _, cx| this.close_session(cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(div().truncate().text_color(theme::strong()).child(title))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .px(px(6.))
                                    .py(px(1.))
                                    .rounded(px(999.))
                                    .border_1()
                                    .border_color(badge_col)
                                    .text_size(px(10.))
                                    .text_color(badge_col)
                                    .child(badge.label),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(theme::faint())
                                    .child(model_label),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .pr(px(4.))
                    .child(dot(tone))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme::dim())
                            .child(status),
                    )
                    .child(
                        button("chat-settings", "⚙", Tone::Quiet, self.client.is_some())
                            .w(px(theme::TOUCH))
                            .px(px(0.))
                            .when(self.client.is_some(), |btn| {
                                btn.on_click(cx.listener(|this, _, _, cx| this.open_settings(cx)))
                            }),
                    ),
            );

        let body = if loading {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme::dim())
                .child("Opening the session…")
                .into_any_element()
        } else {
            div()
                .relative()
                .flex_1()
                .w_full()
                .min_h(px(0.))
                .overflow_hidden()
                .flex()
                .flex_col()
                .when(has_more_history, |body| {
                    body.child(
                        div()
                            .flex_none()
                            .flex()
                            .justify_center()
                            .py(px(6.))
                            .border_b_1()
                            .border_color(theme::line())
                            .child(
                                button(
                                    "load-older-history",
                                    if loading_history {
                                        "Loading older…"
                                    } else {
                                        "Load older messages"
                                    },
                                    Tone::Secondary,
                                    !loading_history,
                                )
                                .when(!loading_history, |btn| {
                                    btn.on_click(cx.listener(|this, _, _, cx| {
                                        this.load_older_history(cx);
                                    }))
                                }),
                            ),
                    )
                })
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .w_full()
                        .min_h(px(0.))
                        .overflow_hidden()
                        .child(
                            list(
                                self.chat.list_state.clone(),
                                cx.processor(|this, ix, window, cx| {
                                    this.render_row(ix, window, cx)
                                }),
                            )
                            .size_full()
                            .py(px(12.)),
                        )
                        .when(behind, |list_box| {
                            list_box.child(
                                div()
                                    .absolute()
                                    .bottom(px(10.))
                                    .left_0()
                                    .right_0()
                                    .flex()
                                    .justify_center()
                                    .child(
                                        button("chat-tail", "Jump to latest", Tone::Primary, true)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.jump_to_tail(cx);
                                            })),
                                    ),
                            )
                        }),
                )
                .into_any_element()
        };

        let answering_question = self.chat.typing.is_some();
        let action = if has_text {
            button(
                "chat-send",
                if answering_question { "Answer" } else { "Send" },
                Tone::Primary,
                !loading,
            )
            .when(!loading, |send| {
                send.on_click(cx.listener(|this, _, window, cx| this.send_message(window, cx)))
            })
        } else if running {
            button("chat-stop", "Stop", Tone::Danger, true)
                .on_click(cx.listener(|this, _, _, cx| this.stop_turn(cx)))
        } else {
            button("chat-send", "Send", Tone::Primary, false)
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
            .children(banner.map(|text| {
                div()
                    .w_full()
                    .flex_none()
                    .px(px(theme::GUTTER))
                    .py(px(6.))
                    .text_size(px(13.))
                    .text_color(theme::red())
                    .child(text)
            }))
            .when(answering_question, |chat| {
                chat.child(
                    div()
                        .w_full()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_between()
                        .pl(px(theme::GUTTER))
                        .pr(px(8.))
                        .border_t_1()
                        .border_color(theme::line())
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(theme::cyan())
                                .child("Your next message answers the question"),
                        )
                        .child(
                            button("answer-cancel", "Cancel", Tone::Quiet, true).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.chat.typing = None;
                                    cx.notify();
                                }),
                            ),
                        ),
                )
            })
            .child(
                div()
                    .w_full()
                    .flex_none()
                    .flex()
                    .items_end()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(theme::line())
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(self.chat.composer.clone()),
                    )
                    .child(action.h(px(theme::TOUCH + 2.))),
            )
    }
}
