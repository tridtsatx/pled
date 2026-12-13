//! The cards that wait for an answer: a permission to allow or deny, a question to answer.

use gpui::{AnyElement, Context, div, prelude::*, px};
use pled_harness_types::{PermissionDecision, PermissionRequest, Question, QuestionAnswer};

use crate::app::Root;
use crate::chat::RowKey;
use crate::format::clip;

use super::chat_rows::{DETAIL_CHARS, DETAIL_LINES, mono_block, risk_label};
use super::theme;
use super::widgets::{Tone, button, card, dot};

impl Root {
    pub(super) fn permission_card(
        &self,
        request: &PermissionRequest,
        answering: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = RowKey::Permission(request.id.clone());
        let open = self.is_open(&key);
        let detail = clip(&request.detail, DETAIL_LINES, DETAIL_CHARS);
        let shown = if open {
            request.detail.as_str()
        } else {
            detail.text
        };
        let more = self.more_toggle(key, detail.hidden_lines, cx);
        let decide = |label: &'static str, id: &'static str, tone, decision| {
            let permission = request.id.clone();
            let mut choice = button(id, label, tone, !answering);
            if !answering {
                choice = choice.on_click(cx.listener(move |this, _, _, cx| {
                    this.answer_permission(permission.clone(), decision, cx);
                }));
            }
            choice
        };
        let risk = request.risk.map(risk_label);
        let card = card()
            .border_color(theme::yellow())
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(dot(theme::yellow()))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(13.))
                            .text_color(theme::yellow())
                            .child(format!("{} asks permission", request.agent_name)),
                    )
                    .children(risk.map(|(text, color)| {
                        div().text_size(px(12.)).text_color(color).child(text)
                    })),
            )
            .child(
                div()
                    .text_color(theme::strong())
                    .child(request.title.clone()),
            )
            .when(!shown.is_empty(), |card| {
                card.child(mono_block(shown.to_string()))
            })
            .children(more)
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(
                        decide("Deny", "perm-deny", Tone::Danger, PermissionDecision::Deny)
                            .flex_1(),
                    )
                    .child(
                        decide(
                            "Allow",
                            "perm-allow",
                            Tone::Primary,
                            PermissionDecision::AllowOnce,
                        )
                        .flex_1(),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(
                        decide(
                            "Allow for session",
                            "perm-session",
                            Tone::Secondary,
                            PermissionDecision::AllowSession,
                        )
                        .flex_1(),
                    )
                    .when(request.project_rule.is_some(), |actions| {
                        actions.child(
                            decide(
                                "Always in project",
                                "perm-project",
                                Tone::Secondary,
                                PermissionDecision::AllowProject,
                            )
                            .flex_1(),
                        )
                    }),
            )
            .when(answering, |card| {
                card.child(
                    div()
                        .text_size(px(13.))
                        .text_color(theme::dim())
                        .child("Sending your answer…"),
                )
            });
        div()
            .w_full()
            .px(px(theme::GUTTER))
            .py(px(8.))
            .child(card)
            .into_any_element()
    }

    pub(super) fn question_card(
        &self,
        question: &Question,
        picked: &[usize],
        answering: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = question.id.clone();
        let options = question.options.iter().enumerate().map(|(ix, option)| {
            let id = id.clone();
            let mut text = option.label.clone();
            if option.recommended {
                text.push_str(" (recommended)");
            }
            // A multi-select option that is ticked looks pressed.
            let tone = if picked.contains(&ix) {
                Tone::Primary
            } else {
                Tone::Secondary
            };
            let mut choice = button(("question-option", ix), text, tone, !answering);
            if !answering {
                let multi = question.multi_select;
                choice = choice.on_click(cx.listener(move |this, _, _, cx| {
                    if multi {
                        this.pick_option(&id, ix, cx);
                    } else {
                        this.answer_question(id.clone(), QuestionAnswer::choice(ix), cx);
                    }
                }));
            }
            div().flex().flex_col().gap(px(4.)).child(choice).when(
                !option.description.is_empty(),
                |option_box| {
                    option_box.child(
                        div()
                            .px(px(4.))
                            .text_size(px(12.))
                            .text_color(theme::dim())
                            .child(option.description.clone()),
                    )
                },
            )
        });
        let ready = !picked.is_empty();
        let done = {
            let id = id.clone();
            let picked = picked.to_vec();
            button("question-done", "Done", Tone::Primary, ready && !answering).when(
                ready && !answering,
                |done| {
                    done.on_click(cx.listener(move |this, _, _, cx| {
                        let answer = QuestionAnswer {
                            selected: picked.clone(),
                            ..QuestionAnswer::default()
                        };
                        this.answer_question(id.clone(), answer, cx);
                    }))
                },
            )
        };
        let typing = self.chat.typing.as_ref() == Some(&id);
        let type_id = id.clone();
        let skip_id = id.clone();
        let card = card()
            .border_color(theme::cyan())
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(theme::cyan())
                    .child(format!(
                        "{} asks · {}",
                        question.agent_name, question.header
                    )),
            )
            .child(
                div()
                    .text_color(theme::strong())
                    .child(question.question.clone()),
            )
            .children(options)
            .when(question.multi_select, |card| {
                card.child(done).child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme::dim())
                        .child("Tick everything that applies, then tap Done."),
                )
            })
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(
                        button(
                            "question-type",
                            if typing {
                                "Typing below…"
                            } else {
                                "Type an answer"
                            },
                            Tone::Quiet,
                            !answering,
                        )
                        .when(!answering, |type_button| {
                            type_button.on_click(cx.listener(move |this, _, window, cx| {
                                this.type_answer(type_id.clone(), window, cx);
                            }))
                        }),
                    )
                    .child(
                        button("question-skip", "Skip", Tone::Quiet, !answering).when(
                            !answering,
                            |skip| {
                                skip.on_click(cx.listener(move |this, _, _, cx| {
                                    this.answer_question(
                                        skip_id.clone(),
                                        QuestionAnswer::cancelled(),
                                        cx,
                                    );
                                }))
                            },
                        ),
                    ),
            )
            .when(answering, |card| {
                card.child(
                    div()
                        .text_size(px(13.))
                        .text_color(theme::dim())
                        .child("Sending your answer…"),
                )
            });
        div()
            .w_full()
            .px(px(theme::GUTTER))
            .py(px(8.))
            .child(card)
            .into_any_element()
    }
}
