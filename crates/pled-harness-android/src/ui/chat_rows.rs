//! The rows of the chat list: messages, tool calls, notices, and the prompts waiting for you.

use gpui::{AnyElement, Context, Div, Window, div, prelude::*, px, relative};
use pled_harness_types::{RiskLevel, ToastLevel, ToolStatus, TranscriptItem, TranscriptKind};

use crate::app::Root;
use crate::chat::{Row, RowKey};
use crate::format::clip;

use super::markdown_view::markdown;
use super::theme;
use super::widgets::{Tone, button, dot};

/// Longest a message or a prompt's detail shows before "Show more".
const TEXT_LINES: usize = 40;
const TEXT_CHARS: usize = 4_000;
pub(super) const DETAIL_LINES: usize = 8;
pub(super) const DETAIL_CHARS: usize = 1_000;

fn row_box() -> Div {
    div()
        .w_full()
        .px(px(theme::GUTTER))
        .py(px(6.))
        .flex()
        .flex_col()
        .gap(px(6.))
}

fn note(text: impl Into<gpui::SharedString>, color: gpui::Rgba) -> AnyElement {
    row_box()
        .text_size(px(14.))
        .text_color(color)
        .child(text.into())
        .into_any_element()
}

pub(super) fn mono_block(text: impl Into<gpui::SharedString>) -> Div {
    div()
        .w_full()
        .p(px(10.))
        .rounded(px(8.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::surface())
        .font_family(theme::MONO)
        .text_size(px(theme::SMALL_SIZE))
        .text_color(theme::fg())
        .child(text.into())
}

fn level_color(level: ToastLevel) -> gpui::Rgba {
    match level {
        ToastLevel::Info => theme::dim(),
        ToastLevel::Success => theme::green(),
        ToastLevel::Warn => theme::yellow(),
        ToastLevel::Error => theme::red(),
    }
}

fn status_color(status: ToolStatus) -> gpui::Rgba {
    match status {
        ToolStatus::Running => theme::cyan(),
        ToolStatus::Ok => theme::green(),
        ToolStatus::Error => theme::red(),
        ToolStatus::Backgrounded | ToolStatus::Denied => theme::yellow(),
    }
}

fn status_text(status: ToolStatus) -> &'static str {
    match status {
        ToolStatus::Running => "running",
        ToolStatus::Ok => "done",
        ToolStatus::Error => "failed",
        ToolStatus::Backgrounded => "background",
        ToolStatus::Denied => "denied",
    }
}

pub(super) fn risk_label(risk: RiskLevel) -> (&'static str, gpui::Rgba) {
    match risk {
        RiskLevel::Safe => ("safe", theme::green()),
        RiskLevel::Low => ("low risk", theme::dim()),
        RiskLevel::Confirm => ("needs care", theme::yellow()),
        RiskLevel::Catastrophic => ("dangerous", theme::red()),
    }
}

impl Root {
    pub(crate) fn render_row(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(row) = self.chat.model.as_ref().and_then(|model| model.row(ix)) else {
            return div().into_any_element();
        };
        match row {
            Row::Item(item) => self.item_row(item, window, cx),
            Row::Permission { request, answering } => self.permission_card(request, answering, cx),
            Row::Question {
                question,
                picked,
                answering,
            } => self.question_card(question, picked, answering, cx),
            Row::Working => note("Working…", theme::dim()),
            Row::Failure(message) => note(format!("Turn failed: {message}"), theme::red()),
        }
    }

    pub(super) fn is_open(&self, key: &RowKey) -> bool {
        self.chat.expanded.contains(key)
    }

    /// "Show N more lines" / "Show less" under a clipped text; `None` when the text fits.
    pub(super) fn more_toggle(
        &self,
        key: RowKey,
        hidden_lines: usize,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.is_open(&key);
        if hidden_lines == 0 {
            return None;
        }
        let text = if open {
            "Show less".to_string()
        } else {
            format!("Show {hidden_lines} more lines")
        };
        let id = match &key {
            RowKey::Item(seq) => ("more-item", *seq),
            RowKey::Permission(_) | RowKey::Question(_) | RowKey::Working | RowKey::Failure => {
                ("more-prompt", 0)
            }
        };
        Some(
            button(id, text, Tone::Quiet, true)
                .self_start()
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_open(key.clone(), cx)))
                .into_any_element(),
        )
    }

    fn item_row(
        &self,
        item: &TranscriptItem,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = RowKey::Item(item.seq);
        let open = self.is_open(&key);
        match &item.kind {
            TranscriptKind::User { text } => {
                let clipped = clip(text, TEXT_LINES, TEXT_CHARS);
                let shown = if open { text.as_str() } else { clipped.text };
                row_box()
                    .items_end()
                    .child(
                        div()
                            .max_w(relative(0.88))
                            .px(px(12.))
                            .py(px(8.))
                            .rounded(px(14.))
                            .bg(theme::raised())
                            .text_color(theme::strong())
                            .child(shown.to_string()),
                    )
                    .children(self.more_toggle(key, clipped.hidden_lines, cx))
                    .into_any_element()
            }
            TranscriptKind::Assistant { text, .. } if text.is_empty() => div().into_any_element(),
            TranscriptKind::Assistant { text, .. } => {
                let clipped = clip(text, TEXT_LINES, TEXT_CHARS);
                let shown = if open { text.as_str() } else { clipped.text };
                let base = window.text_style().font();
                row_box()
                    .child(markdown(shown, &base, theme::fg().into()))
                    .children(self.more_toggle(key, clipped.hidden_lines, cx))
                    .into_any_element()
            }
            TranscriptKind::ToolCall {
                title,
                status,
                intent,
                preview,
                duration_ms,
                ..
            } => {
                let meta = match duration_ms {
                    Some(ms) if *status != ToolStatus::Running => {
                        format!("{} · {:.1}s", status_text(*status), *ms as f64 / 1000.0)
                    }
                    _ => status_text(*status).to_string(),
                };
                let head = div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(dot(status_color(*status)))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(14.))
                            .text_color(theme::fg())
                            .child(title.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(theme::faint())
                            .child(meta),
                    );
                let body = intent.as_deref().filter(|_| open);
                let has_output = !preview.is_empty();
                row_box()
                    .id(("tool", item.seq))
                    .py(px(8.))
                    .when(has_output, |row| {
                        let key = key.clone();
                        row.on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_open(key.clone(), cx);
                        }))
                    })
                    .child(head)
                    .children(body.map(|intent| {
                        div()
                            .text_size(px(13.))
                            .text_color(theme::dim())
                            .child(intent.to_string())
                    }))
                    .when(open && has_output, |row| {
                        row.child(mono_block(preview.clone()))
                    })
                    .into_any_element()
            }
            TranscriptKind::Notice { level, text } => note(text.clone(), level_color(*level)),
            TranscriptKind::BashCommand {
                command,
                output,
                exit_code,
                ..
            } => {
                let outcome = match exit_code {
                    Some(0) => theme::green(),
                    Some(_) => theme::red(),
                    None => theme::dim(),
                };
                row_box()
                    .id(("bash", item.seq))
                    .on_click({
                        let key = key.clone();
                        cx.listener(move |this, _, _, cx| this.toggle_open(key.clone(), cx))
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(dot(outcome))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .font_family(theme::MONO)
                                    .text_size(px(13.))
                                    .child(format!("$ {command}")),
                            ),
                    )
                    .when(open && !output.is_empty(), |row| {
                        row.child(mono_block(output.clone()))
                    })
                    .into_any_element()
            }
            TranscriptKind::AgentMessage {
                subagent_name,
                text,
                ..
            } => note(
                format!("{subagent_name}: {}", clip(text, 3, 300).text),
                theme::dim(),
            ),
            TranscriptKind::Question { question, answer } => {
                let picked = answer.as_ref().map(|answer| {
                    let labels: Vec<_> = answer
                        .selected
                        .iter()
                        .filter_map(|ix| question.options.get(*ix))
                        .map(|option| option.label.as_str())
                        .chain(answer.free_text.as_deref())
                        .collect();
                    if answer.cancelled {
                        "skipped".to_string()
                    } else {
                        labels.join(", ")
                    }
                });
                note(
                    format!("{} → {}", question.question, picked.unwrap_or_default()),
                    theme::dim(),
                )
            }
            // The model never holds these (see `chat::shown`).
            TranscriptKind::Reasoning { .. }
            | TranscriptKind::Permission(_)
            | TranscriptKind::Images { .. }
            | TranscriptKind::Files { .. } => div().into_any_element(),
        }
    }
}
