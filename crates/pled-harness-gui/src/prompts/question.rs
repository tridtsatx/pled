//! Interactive GPUI card for stepped model questions (`Question` -> `QuestionAnswer`).

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, Context, Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent, Render, SharedString,
    Subscription, Window, div, px,
};
use pled_harness_i18n::t;
use pled_harness_types::{FREE_TEXT_MAX_CHARS, Question, QuestionAnswer, QuestionId};

use crate::icons::question_icon;
use crate::theme::{ActiveTheme as _, mix};
use crate::widgets::{Button, Chip, ChipTone};

use super::inline_input::InlineInput;
use super::logic::{
    QuestionDraft, QuestionKeyAction, apply_option_pick, assemble_question_answer,
    can_submit_question_step, map_question_key,
};
use super::question_render::{
    render_free_text_row, render_option_row, render_progress_badge, render_resolved_questions,
};

/// Key context attached to [`QuestionCard`] so composer keybindings do not fire.
pub const QUESTION_KEY_CONTEXT: &str = "QuestionCard";

/// Callback invoked for each answered or dismissed question with `(question_id, answer)`.
pub type QuestionAnswerCallback = Rc<dyn Fn(QuestionId, QuestionAnswer, &mut Window, &mut App)>;

/// Stepped question prompt supporting single/multi-select options, `1-9` shortcuts,
/// free-text input, and `Back`/`Next`/`Submit` navigation.
pub struct QuestionCard {
    questions: Vec<Question>,
    step: usize,
    drafts: Vec<QuestionDraft>,
    focus_handle: FocusHandle,
    free_text_input: Entity<InlineInput>,
    submitted: bool,
    resolved_summary: Vec<(String, QuestionAnswer)>,
    on_answer: Option<QuestionAnswerCallback>,
    _focus_sub: Subscription,
}

impl QuestionCard {
    /// Creates a stepped question card over `questions` and grabs focus immediately.
    pub fn new(questions: Vec<Question>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let drafts = questions.iter().map(QuestionDraft::for_question).collect();

        let weak_change = cx.weak_entity();
        let weak_submit = cx.weak_entity();
        let weak_cancel = cx.weak_entity();

        let free_text_input = cx.new(|cx| {
            InlineInput::localized(
                pled_harness_i18n::key!("overlay-question-free-text-placeholder"),
                cx,
            )
            .max_chars(FREE_TEXT_MAX_CHARS)
            .on_change(move |text, _window, cx| {
                if let Some(entity) = weak_change.upgrade() {
                    entity.update(cx, |this, cx| {
                        this.on_free_text_changed(text, cx);
                    });
                }
            })
            .on_submit(move |_text, window, cx| {
                if let Some(entity) = weak_submit.upgrade() {
                    entity.update(cx, |this, cx| {
                        this.submit_or_next(window, cx);
                    });
                }
            })
            .on_cancel(move |window, cx| {
                if let Some(entity) = weak_cancel.upgrade() {
                    entity.update(cx, |this, cx| {
                        this.exit_free_text_focus(window, cx);
                    });
                }
            })
        });

        let free_text_focus = free_text_input.read(cx).focus_handle(cx);
        let focus_sub = cx.on_focus(&free_text_focus, window, |this, _window, cx| {
            this.activate_free_text_draft(cx);
        });

        window.focus(&focus_handle, cx);

        Self {
            questions,
            step: 0,
            drafts,
            focus_handle,
            free_text_input,
            submitted: false,
            resolved_summary: Vec::new(),
            on_answer: None,
            _focus_sub: focus_sub,
        }
    }

    /// Convenience constructor for a single [`Question`].
    pub fn single(question: Question, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new(vec![question], window, cx)
    }

    /// Registers the answer callback receiving `(question_id, answer)` on submit or cancel.
    pub fn on_answer(
        mut self,
        handler: impl Fn(QuestionId, QuestionAnswer, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_answer = Some(Rc::new(handler));
        self
    }

    /// Replaces the question queue, resets step state, and grabs focus.
    pub fn set_questions(
        &mut self,
        questions: Vec<Question>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.questions = questions;
        self.step = 0;
        self.drafts = self
            .questions
            .iter()
            .map(QuestionDraft::for_question)
            .collect();
        self.submitted = false;
        self.resolved_summary.clear();
        self.sync_free_text_input(window, cx);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    /// Focuses the question card.
    pub fn focus_card(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
    }

    /// Current 0-based question step index.
    pub fn step(&self) -> usize {
        self.step
    }

    /// Total number of questions in this card.
    pub fn question_count(&self) -> usize {
        self.questions.len()
    }

    /// Returns the currently displayed [`Question`], if any.
    pub fn current_question(&self) -> Option<&Question> {
        self.questions.get(self.step)
    }

    fn sync_free_text_input(&self, window: &Window, cx: &mut Context<Self>) {
        let text = self
            .drafts
            .get(self.step)
            .map(|d| d.free_text.clone())
            .unwrap_or_default();
        self.free_text_input
            .update(cx, |input, cx| input.set_text(text, window, cx));
    }

    fn activate_free_text_draft(&mut self, cx: &mut Context<Self>) {
        let Some(question) = self.questions.get(self.step) else {
            return;
        };
        let option_count = question.options.len();
        let multi = question.multi_select;
        if let Some(draft) = self.drafts.get_mut(self.step) {
            draft.skipped = false;
            draft.focused_row = option_count;
            if !multi {
                draft.using_free_text = true;
                draft.selected.clear();
            }
            cx.notify();
        }
    }

    fn on_free_text_changed(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(question) = self.questions.get(self.step) else {
            return;
        };
        let multi = question.multi_select;
        if let Some(draft) = self.drafts.get_mut(self.step) {
            draft.skipped = false;
            draft.free_text = text.to_string();
            if !multi && !text.trim().is_empty() {
                draft.using_free_text = true;
                draft.selected.clear();
            }
            cx.notify();
        }
    }

    fn exit_free_text_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(question) = self.questions.get(self.step)
            && !question.multi_select
            && let Some(draft) = self.drafts.get_mut(self.step)
            && draft.free_text.trim().is_empty()
        {
            draft.using_free_text = false;
        }
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn pick_option(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(question) = self.questions.get(self.step) else {
            return;
        };
        let count = question.options.len();
        let multi = question.multi_select;
        if let Some(draft) = self.drafts.get_mut(self.step) {
            apply_option_pick(draft, index, count, multi);
        }
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn focus_free_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_free_text_draft(cx);
        self.free_text_input.focus_handle(cx).focus(window, cx);
    }

    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.step == 0 || self.submitted {
            return;
        }
        self.step -= 1;
        self.sync_free_text_input(window, cx);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn skip_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitted {
            return;
        }
        if let Some(draft) = self.drafts.get_mut(self.step) {
            draft.skipped = true;
        }
        self.advance_or_finish(window, cx);
    }

    fn submit_or_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitted {
            return;
        }
        let Some(question) = self.questions.get(self.step) else {
            return;
        };
        let count = question.options.len();
        let multi = question.multi_select;

        let Some(draft) = self.drafts.get_mut(self.step) else {
            return;
        };
        if !can_submit_question_step(draft, count, multi) {
            if draft.focused_row == count {
                self.focus_free_text(window, cx);
                return;
            }
            if !multi && draft.focused_row < count {
                apply_option_pick(draft, draft.focused_row, count, false);
            } else {
                return;
            }
        }
        self.advance_or_finish(window, cx);
    }

    fn advance_or_finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.step + 1 < self.questions.len() {
            self.step += 1;
            self.sync_free_text_input(window, cx);
            window.focus(&self.focus_handle, cx);
            cx.notify();
            return;
        }

        self.submitted = true;
        let pairs: Vec<(QuestionId, String, QuestionAnswer)> = self
            .questions
            .iter()
            .zip(self.drafts.iter())
            .map(|(q, draft)| {
                let answer = assemble_question_answer(draft, q.options.len(), q.multi_select);
                (q.id.clone(), q.question.clone(), answer)
            })
            .collect();

        self.resolved_summary = pairs
            .iter()
            .map(|(_, prompt, answer)| (prompt.clone(), answer.clone()))
            .collect();

        if let Some(callback) = self.on_answer.clone() {
            for (id, _, answer) in pairs {
                callback(id, answer, window, cx);
            }
        }
        cx.notify();
    }

    fn cancel_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitted {
            return;
        }
        self.submitted = true;
        let ids: Vec<(QuestionId, String)> = self
            .questions
            .iter()
            .map(|q| (q.id.clone(), q.question.clone()))
            .collect();
        self.resolved_summary = ids
            .iter()
            .map(|(_, prompt)| (prompt.clone(), QuestionAnswer::cancelled()))
            .collect();

        if let Some(callback) = self.on_answer.clone() {
            for (id, _) in ids {
                callback(id, QuestionAnswer::cancelled(), window, cx);
            }
        }
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.submitted {
            return;
        }
        // Let the free-text input handle typing, arrows, Enter, and Esc when focused.
        if self
            .free_text_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            return;
        }

        let Some(question) = self.questions.get(self.step) else {
            return;
        };
        let count = question.options.len();
        let multi = question.multi_select;
        let ks = &event.keystroke;
        let ctrl_or_alt_or_cmd = ks.modifiers.control || ks.modifiers.alt || ks.modifiers.platform;

        match map_question_key(
            &ks.key,
            ks.key_char.as_deref(),
            ctrl_or_alt_or_cmd,
            count,
            multi,
        ) {
            QuestionKeyAction::SelectOption(index) => {
                self.pick_option(index, window, cx);
                cx.stop_propagation();
            }
            QuestionKeyAction::ActivateFreeText => {
                self.focus_free_text(window, cx);
                cx.stop_propagation();
            }
            QuestionKeyAction::MoveFocus(delta) => {
                if let Some(draft) = self.drafts.get_mut(self.step) {
                    let total_rows = (count + 1) as isize;
                    let next = (draft.focused_row as isize + delta).rem_euclid(total_rows) as usize;
                    draft.focused_row = next;
                    if !multi {
                        if next < count {
                            apply_option_pick(draft, next, count, false);
                        } else {
                            draft.using_free_text = true;
                            draft.selected.clear();
                        }
                    }
                    cx.notify();
                }
                cx.stop_propagation();
            }
            QuestionKeyAction::ToggleFocused => {
                let focused_row = self
                    .drafts
                    .get(self.step)
                    .map(|d| d.focused_row)
                    .unwrap_or(0);
                if focused_row == count {
                    self.focus_free_text(window, cx);
                } else {
                    self.pick_option(focused_row, window, cx);
                }
                cx.stop_propagation();
            }
            QuestionKeyAction::SubmitOrNext => {
                // If a child button is explicitly focused via Tab, let Enter click it.
                if !self.focus_handle.is_focused(window) {
                    return;
                }
                self.submit_or_next(window, cx);
                cx.stop_propagation();
            }
            QuestionKeyAction::Cancel => {
                self.cancel_all(window, cx);
                cx.stop_propagation();
            }
            QuestionKeyAction::None => {}
        }
    }
}

impl Focusable for QuestionCard {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for QuestionCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();

        if self.submitted {
            return render_resolved_questions(&self.questions, &self.resolved_summary, theme);
        }

        let Some(question) = self.questions.get(self.step) else {
            return div().into_any_element();
        };
        let draft = self
            .drafts
            .get(self.step)
            .cloned()
            .unwrap_or_else(|| QuestionDraft::for_question(question));

        let total = self.questions.len();
        let is_last = self.step + 1 >= total;
        let option_count = question.options.len();
        let multi = question.multi_select;
        let can_submit = can_submit_question_step(&draft, option_count, multi);
        let border_color = mix(theme.line_strong, theme.cyan, 0.45);
        let is_card_focused = self.focus_handle.contains_focused(window, cx);
        let focus_shadow = theme.focus_ring_shadow();

        let header_chip = (!question.header.trim().is_empty())
            .then(|| Chip::new(question.header.clone()).tone(ChipTone::Cyan));
        let progress_badge = render_progress_badge(self.step, total, theme);

        let option_rows = question.options.iter().enumerate().map(|(ix, opt)| {
            render_option_row(
                ix,
                opt,
                draft.selected.contains(&ix),
                draft.focused_row == ix && is_card_focused,
                multi,
                theme,
                cx.listener(move |this, _, window, cx| {
                    this.pick_option(ix, window, cx);
                }),
            )
        });

        let free_text_active = if multi {
            !draft.free_text.trim().is_empty()
                || self
                    .free_text_input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
        } else {
            draft.using_free_text
        };
        let free_text_row = render_free_text_row(
            option_count,
            free_text_active,
            self.free_text_input.clone(),
            theme,
            cx.listener(|this, _, window, cx| {
                this.focus_free_text(window, cx);
            }),
        );

        let max_pick_key = (option_count + 1).min(9);
        let hint_text = match (multi, is_last) {
            (true, true) => t!("overlay-question-hint-multi-submit", max = max_pick_key),
            (true, false) => t!("overlay-question-hint-multi-continue", max = max_pick_key),
            (false, true) => t!("overlay-question-hint-single-submit", max = max_pick_key),
            (false, false) => t!("overlay-question-hint-single-continue", max = max_pick_key),
        };

        div()
            .id(("question-card", cx.entity_id()))
            .key_context(QUESTION_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .flex()
            .flex_col()
            .w_full()
            .max_h(crate::frame::size(window, cx).height - gpui::px(16.0))
            .rounded(theme.radii.md)
            .border(theme.borders.thin)
            .border_color(border_color)
            .bg(theme.surface)
            .overflow_hidden()
            .when(is_card_focused, |this| this.shadow(vec![focus_shadow]))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .px(theme.spacing.s12)
                    .py(theme.spacing.s8)
                    .bg(theme.cyan_soft)
                    .border_b(theme.borders.thin)
                    .border_color(theme.line)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(theme.spacing.s8)
                            .flex_shrink_0()
                            .child(question_icon(theme.cyan, px(16.0)))
                            .child(
                                div()
                                    .text_size(theme.font_sizes.fs_13)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.fg_strong)
                                    .child(t!(
                                        "overlay-question-asks",
                                        agent = &question.agent_name
                                    )),
                            ),
                    )
                    .children(header_chip)
                    .when(multi, |this| {
                        this.child(
                            Chip::new(t!("overlay-question-chip-multi-select"))
                                .tone(ChipTone::Neutral),
                        )
                    })
                    .children(progress_badge),
            )
            .child(
                div()
                    .px(theme.spacing.s12)
                    .pt(theme.spacing.s12)
                    .pb(theme.spacing.s8)
                    .text_size(theme.font_sizes.fs_14)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.fg_strong)
                    .child(question.question.clone()),
            )
            .child(
                div()
                    .id(("question-options-scroll", cx.entity_id()))
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .flex_shrink(1.0)
                    .overflow_y_scroll()
                    .gap(theme.spacing.s2)
                    .px(theme.spacing.s8)
                    .children(option_rows)
                    .child(free_text_row),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.spacing.s6)
                    .p(theme.spacing.s12)
                    .child(
                        Button::new(
                            "question-submit",
                            if is_last {
                                t!("overlay-question-button-submit")
                            } else {
                                t!("overlay-question-button-next")
                            },
                        )
                        .primary()
                        .disabled(!can_submit)
                        .kbd(SharedString::new_static("Enter"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.submit_or_next(window, cx);
                        })),
                    )
                    .when(self.step > 0, |this| {
                        this.child(
                            Button::new("question-back", t!("overlay-question-button-back"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.go_back(window, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("question-skip", t!("overlay-question-button-skip"))
                            .ghost()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.skip_step(window, cx);
                            })),
                    )
                    .child(
                        div()
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(hint_text),
                    ),
            )
            .into_any_element()
    }
}
