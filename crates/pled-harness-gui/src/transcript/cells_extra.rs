//! Secondary per-cell renderers (subagent messages, answered questions, turn-end stats,
//! history pager banner, and live working indicator).

use std::time::Instant;

use gpui::prelude::*;
use gpui::{AnyElement, App, FontWeight, SharedString, Window, div, px};
use pled_harness_i18n::t;
use pled_harness_types::{AgentMessageDirection, AgentReply, Question, QuestionAnswer};

use crate::icons::{hierarchy_icon, question_icon};
use crate::theme::ActiveTheme as _;
use crate::widgets::activity::{elapsed_label, loading_dots, pulse, spinner};
use crate::widgets::{Button, ButtonSize, ButtonVariant};

/// Renders an orchestrator <-> subagent message exchange row.
pub fn render_agent_message_cell(
    cell_id: u64,
    subagent_name: &str,
    direction: AgentMessageDirection,
    text: &str,
    reply: Option<&AgentReply>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let header = match direction {
        AgentMessageDirection::ToSubagent => {
            t!("transcript-agent-to-subagent", name = subagent_name)
        }
        AgentMessageDirection::Question => {
            t!("transcript-agent-question", name = subagent_name)
        }
    };
    let reply_summary = reply.map(|r| match r {
        AgentReply::Answered { text } => t!("transcript-agent-replied", text = text),
        AgentReply::Unanswered => t!("transcript-agent-unanswered"),
        AgentReply::Failed => t!("transcript-agent-delivery-failed"),
        AgentReply::Cancelled => t!("transcript-agent-cancelled"),
    });

    div()
        .id(("transcript-agent-msg", cell_id))
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .overflow_hidden()
        .px(theme.spacing.s12)
        .py(theme.spacing.s8)
        .rounded(theme.radii.md)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.surface)
        .flex()
        .flex_col()
        .gap(theme.spacing.s4)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .min_w_0()
                .gap(theme.spacing.s6)
                .child(hierarchy_icon(theme.accent_text, px(13.0)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family(theme.fonts.ui.clone())
                        .text_size(theme.font_sizes.fs_12)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg)
                        .child(header),
                ),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .font_family(theme.fonts.ui.clone())
                .text_size(theme.font_sizes.fs_13)
                .text_color(theme.fg_dim)
                .child(text.to_owned()),
        )
        .when_some(reply_summary, |this, summary| {
            this.child(
                div()
                    .w_full()
                    .min_w_0()
                    .pt(theme.spacing.s2)
                    .font_family(theme.fonts.ui.clone())
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_faint)
                    .child(summary),
            )
        })
        .into_any_element()
}

/// Renders an already-answered model question as a compact resolved card.
pub fn render_answered_question_cell(
    cell_id: u64,
    question: &Question,
    answer: &QuestionAnswer,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let summary = if answer.cancelled {
        t!("transcript-question-dismissed")
    } else {
        let mut parts: Vec<String> = answer
            .selected
            .iter()
            .filter_map(|&idx| question.options.get(idx).map(|opt| opt.label.clone()))
            .collect();
        if let Some(free) = answer.free_text.as_deref().filter(|s| !s.trim().is_empty()) {
            parts.push(free.trim().to_owned());
        }
        if parts.is_empty() {
            t!("transcript-question-answered")
        } else {
            parts.join(", ")
        }
    };

    div()
        .id(("transcript-question-done", cell_id))
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .overflow_hidden()
        .px(theme.spacing.s12)
        .py(theme.spacing.s8)
        .rounded(theme.radii.md)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.surface)
        .flex()
        .flex_col()
        .gap(theme.spacing.s4)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .min_w_0()
                .gap(theme.spacing.s6)
                .child(question_icon(theme.fg_dim, px(13.0)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family(theme.fonts.ui.clone())
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(question.question.clone()),
                ),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .pl(px(19.0))
                .font_family(theme.fonts.ui.clone())
                .text_size(theme.font_sizes.fs_13)
                .text_color(theme.fg_strong)
                .child(summary),
        )
        .into_any_element()
}

/// Renders a subtle turn-end stats line (`tokens · duration · speed`).
pub fn render_turn_end_cell(cell_id: u64, stats: String, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .id(("transcript-turn-end", cell_id))
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s8)
        .py(theme.spacing.s4)
        .child(div().flex_1().h(theme.borders.thin).bg(theme.line))
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_faint)
                .child(stats),
        )
        .child(div().flex_1().h(theme.borders.thin).bg(theme.line))
        .into_any_element()
}

/// Renders the top-of-timeline older history pager trigger.
pub fn render_history_banner(
    loading: bool,
    on_load: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .id("transcript-history-banner")
        .w_full()
        .flex()
        .flex_row()
        .justify_center()
        .py(theme.spacing.s8)
        .child(
            Button::new(
                "transcript-load-older-btn",
                SharedString::from(if loading {
                    t!("transcript-history-loading")
                } else {
                    t!("transcript-history-load")
                }),
            )
            .variant(ButtonVariant::Secondary)
            .size(ButtonSize::Sm)
            .disabled(loading)
            .on_click(move |_, window, cx| on_load(window, cx)),
        )
        .into_any_element()
}

/// Zed shows the turn timer next to the working row only past this age.
/// What the trailing working row shows.
pub struct WorkingRow<'a> {
    pub label: &'a str,
    pub started_at: Option<Instant>,
    pub awaiting_approval: bool,
    /// Estimated output tokens of the turn so far.
    pub tokens: u64,
    /// Session reasoning effort ("xhigh"), if any.
    pub effort: Option<&'a str>,
}

/// "↓ 1.2k tokens · xhigh effort": the static half of the working row's
/// detail (the elapsed time before it ticks on its own).
pub fn working_detail(tokens: u64, effort: Option<&str>) -> String {
    let mut parts = Vec::with_capacity(2);
    if tokens > 0 {
        parts.push(t!(
            "transcript-working-tokens",
            tokens = crate::format::format_tokens_compact(tokens)
        ));
    }
    if let Some(effort) = effort.filter(|e| !e.is_empty()) {
        parts.push(t!("transcript-working-effort", effort = effort));
    }
    parts.join(" · ")
}

/// The first non-blank line of `text`, marked with `…` when more follow (a multi-line
/// command would otherwise wrap the one-line working row onto several lines).
pub fn single_line_label(text: &str) -> String {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = lines.next().unwrap_or_default();
    if lines.next().is_some() {
        format!("{first} …")
    } else {
        first.to_owned()
    }
}

/// Renders the trailing working row; it exists only while a turn is active, so
/// everything in it animates. Like Claude Code's status line it reads
/// "Thinking… 12s · ↓ 1.2k tokens · xhigh effort" from the first second.
pub fn render_working_cell(row: WorkingRow<'_>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let text = div()
        .font_family(theme.fonts.ui.clone())
        .text_size(theme.font_sizes.fs_12)
        .text_color(theme.fg_dim);
    let label_el = if row.awaiting_approval {
        text.flex()
            .flex_row()
            .child(t!("transcript-working-waiting-approval"))
            .child(loading_dots("transcript-working-dots"))
            .into_any_element()
    } else {
        // One line however long the phase title is (a bash heredoc): the label gives
        // way, the meta next to it keeps its room.
        let pulsing = pulse(
            text.truncate().child(single_line_label(row.label)),
            "transcript-working-pulse",
        );
        div()
            .min_w_0()
            .flex_1()
            .overflow_hidden()
            .truncate()
            .child(pulsing)
            .into_any_element()
    };
    let detail = working_detail(row.tokens, row.effort);
    let meta = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .whitespace_nowrap()
        .font_family(theme.fonts.ui.clone())
        .text_size(theme.font_sizes.fs_11)
        .text_color(theme.fg_faint)
        .when_some(row.started_at, |this, started| {
            this.child(elapsed_label("transcript-working-elapsed", started))
        })
        .when(!detail.is_empty(), |this| {
            let sep = if row.started_at.is_some() { " · " } else { "" };
            this.child(format!("{sep}{detail}"))
        });
    div()
        .id("transcript-working-row")
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s8)
        .py(theme.spacing.s6)
        .child(spinner(
            "transcript-working-spinner",
            theme.accent,
            px(13.0),
        ))
        .child(label_el)
        .child(meta)
        .into_any_element()
}
