//! Rendering helpers for [`super::AgentPeek`].

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, MouseButton, div, px};
use pled_harness_i18n::t;
use pled_harness_types::time::{format_duration_ms, format_tokens};
use pled_harness_types::{AgentStatus, ToastLevel};

use crate::icons::{
    arrow_up_right_icon, check_icon, messages_icon, minus_icon, pause_alert_icon, stop_icon, x_icon,
};
use crate::theme::{Theme, mix};
use crate::transcript::tools::{GroupRow, ToolRow};
use crate::widgets::activity::{spinner, spinner_if};
use crate::widgets::{Button, ButtonSize, Chip, ChipTone, IconButton, Scrollbar};

use super::logic::{PeekEntry, PeekMessageKind, agent_status_label, agent_works};
use super::{AGENT_PEEK_KEY_CONTEXT, AgentPeek};

impl AgentPeek {
    /// The agent is working: its spinners animate only then.
    fn works(&self) -> bool {
        agent_works(&self.data.info, self.data.turn_active)
    }

    fn render_status_icon(&self, status: AgentStatus, theme: &Theme) -> AnyElement {
        let slot = div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(16.0))
            .h(px(18.0))
            .flex_shrink_0();
        match status {
            AgentStatus::Thinking | AgentStatus::RunningTool => slot
                .child(spinner_if(
                    "peek-status-spinner",
                    self.works(),
                    theme.accent,
                    px(13.0),
                ))
                .into_any_element(),
            AgentStatus::WaitingApproval | AgentStatus::WaitingParent => slot
                .child(pause_alert_icon(theme.yellow, px(13.0)))
                .into_any_element(),
            AgentStatus::Idle => slot
                .child(div().size(px(7.0)).rounded_full().bg(theme.fg_dim))
                .into_any_element(),
            AgentStatus::Finished => slot
                .child(check_icon(theme.green, px(14.0)))
                .into_any_element(),
            AgentStatus::Failed => slot.child(x_icon(theme.red, px(14.0))).into_any_element(),
            AgentStatus::Stopped => slot
                .child(minus_icon(theme.fg_dim, px(14.0)))
                .into_any_element(),
        }
    }

    fn status_chip_tone(status: AgentStatus) -> ChipTone {
        match status {
            AgentStatus::Thinking | AgentStatus::RunningTool => ChipTone::Accent,
            AgentStatus::WaitingApproval | AgentStatus::WaitingParent => ChipTone::Yellow,
            AgentStatus::Finished => ChipTone::Green,
            AgentStatus::Failed => ChipTone::Red,
            AgentStatus::Idle | AgentStatus::Stopped => ChipTone::Neutral,
        }
    }

    fn render_entry(&self, ix: usize, entry: &PeekEntry, theme: &Theme) -> AnyElement {
        let live = self.works();
        let agent_id = &self.data.info.id;
        match entry {
            PeekEntry::Tool(row) => {
                let id = format!("peek-tool-{agent_id}-{}-{ix}", row.id);
                ToolRow::new(gpui::ElementId::Name(id.into()), (**row).clone())
                    .live(live)
                    .into_any_element()
            }
            PeekEntry::ToolGroup(group) => {
                let id = format!("peek-group-{agent_id}-{}-{ix}", group.id);
                GroupRow::new(gpui::ElementId::Name(id.into()), group.clone())
                    .live(live)
                    .into_any_element()
            }
            PeekEntry::Message { kind, text, .. } => {
                let (text_color, italic) = match kind {
                    PeekMessageKind::Assistant => (theme.fg, false),
                    PeekMessageKind::User => (theme.fg_strong, false),
                    PeekMessageKind::Reasoning => (theme.fg_dim, true),
                    PeekMessageKind::Notice(level) => match level {
                        ToastLevel::Info => (theme.fg_dim, false),
                        ToastLevel::Success => (theme.green, false),
                        ToastLevel::Warn => (theme.yellow, false),
                        ToastLevel::Error => (theme.red, false),
                    },
                    PeekMessageKind::Question => (theme.cyan, false),
                    PeekMessageKind::AgentExchange => (theme.fg_dim, false),
                    PeekMessageKind::Images => (theme.fg_faint, false),
                };
                div()
                    .px(theme.spacing.s8)
                    .py(theme.spacing.s2)
                    .text_size(theme.font_sizes.fs_12)
                    .line_height(px(17.0))
                    .text_color(text_color)
                    .when(italic, |this| this.italic())
                    .child(text.clone())
                    .into_any_element()
            }
            PeekEntry::Permission { title, detail, .. } => div()
                .mx(theme.spacing.s4)
                .my(theme.spacing.s4)
                .p(theme.spacing.s8)
                .rounded(theme.radii.sm)
                .border(theme.borders.thin)
                .border_color(mix(theme.line_strong, theme.yellow, 0.45))
                .bg(theme.yellow_soft)
                .flex()
                .flex_col()
                .gap(theme.spacing.s2)
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_12)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.yellow)
                        .child(title.clone()),
                )
                .when(!detail.is_empty(), |this| {
                    this.child(
                        div()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg)
                            .line_clamp(2)
                            .child(detail.clone()),
                    )
                })
                .into_any_element(),
        }
    }

    pub(super) fn render_peek_body(
        &self,
        viewport_w: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let peek_w = (viewport_w - 24.0).clamp(260.0, 420.0);
        let entity_id = cx.entity_id();
        let info = &self.data.info;
        let live = info.status.is_live();
        let active = info.status.is_active();
        let model_label = info.model.display_name();
        let effort_label = info.effort.as_str();
        let elapsed_label = format_duration_ms(self.data.elapsed_ms);
        let tok = format_tokens(info.tokens_in + info.tokens_out);
        let tokens_label = t!("overlay-peek-tokens", tokens = tok);
        let cost_label = self.data.cost_usd.map(|c| format!("${c:.2}"));

        let header = div()
            .flex()
            .flex_row()
            .items_start()
            .gap(theme.spacing.s8)
            .px(theme.spacing.s12)
            .pt(theme.spacing.s8)
            .pb(theme.spacing.s6)
            .child(self.render_status_icon(info.status, theme))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(theme.spacing.s2)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(theme.spacing.s6)
                            .min_w_0()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(theme.font_sizes.fs_13)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.fg_strong)
                                    .truncate()
                                    .child(info.name.clone()),
                            )
                            .child(
                                Chip::new(agent_status_label(info.status))
                                    .tone(Self::status_chip_tone(info.status)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(theme.spacing.s6)
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(div().text_color(theme.fg_dim).child(model_label))
                            .child(effort_label)
                            .child("·")
                            .child(elapsed_label)
                            .child("·")
                            .child(tokens_label)
                            .when_some(cost_label, |this, cost| {
                                this.child("·")
                                    .child(div().text_color(theme.fg_dim).child(cost))
                            }),
                    ),
            )
            .child(
                IconButton::new(("peek-close", entity_id), x_icon(theme.fg_dim, px(13.0)))
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close(window, cx);
                    })),
            );

        let task = &self.data.task;
        let task_line = div()
            .px(theme.spacing.s12)
            .pb(theme.spacing.s8)
            .text_size(theme.font_sizes.fs_12)
            .line_height(px(17.0))
            .text_color(theme.fg_dim)
            .line_clamp(2)
            .child(t!("overlay-peek-task", task = task));

        let rows: Vec<AnyElement> = self
            .entries
            .iter()
            .enumerate()
            .map(|(ix, entry)| self.render_entry(ix, entry, theme))
            .collect();

        let transcript_area = div()
            .relative()
            .w_full()
            .bg(theme.surface)
            .border_t(theme.borders.thin)
            .border_b(theme.borders.thin)
            .border_color(theme.line)
            .child(
                div()
                    .id(("peek-scroll-body", entity_id))
                    .w_full()
                    .max_h(px(260.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_handle)
                    .child(
                        div()
                            .w_full()
                            .p(theme.spacing.s6)
                            .flex()
                            .flex_col()
                            .gap(theme.spacing.s2)
                            .when(self.omitted_count > 0, |this| {
                                let omitted = self.omitted_count;
                                this.child(
                                    div()
                                        .px(theme.spacing.s8)
                                        .py(theme.spacing.s2)
                                        .font_family(theme.fonts.mono.clone())
                                        .text_size(theme.font_sizes.fs_11)
                                        .text_color(theme.fg_faint)
                                        .child(t!("overlay-peek-earlier-rows", count = omitted)),
                                )
                            })
                            .when(rows.is_empty() && !active, |this| {
                                this.child(
                                    div()
                                        .px(theme.spacing.s8)
                                        .py(theme.spacing.s6)
                                        .text_size(theme.font_sizes.fs_12)
                                        .text_color(theme.fg_faint)
                                        .child(t!("overlay-peek-empty")),
                                )
                            })
                            .children(rows)
                            .when(active, |this| {
                                let activity = info
                                    .activity
                                    .as_deref()
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_owned)
                                    .unwrap_or_else(|| t!("overlay-peek-working"));
                                this.child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(theme.spacing.s6)
                                        .px(theme.spacing.s8)
                                        .py(theme.spacing.s4)
                                        .text_size(theme.font_sizes.fs_12)
                                        .text_color(theme.fg_dim)
                                        .when(self.works(), |this| {
                                            this.child(spinner(
                                                "peek-activity-spinner",
                                                theme.accent,
                                                px(12.0),
                                            ))
                                        })
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .child(format!("{activity}…")),
                                        ),
                                )
                            })
                            .when_some(
                                info.summary.as_ref().filter(|s| {
                                    !s.trim().is_empty() && info.status == AgentStatus::Finished
                                }),
                                |this, summary| {
                                    this.child(
                                        div()
                                            .px(theme.spacing.s8)
                                            .py(theme.spacing.s4)
                                            .text_size(theme.font_sizes.fs_12)
                                            .text_color(theme.fg)
                                            .line_clamp(3)
                                            .child(t!("overlay-peek-result", summary = summary)),
                                    )
                                },
                            )
                            .when_some(
                                info.error.as_ref().filter(|e| {
                                    !e.trim().is_empty() && info.status == AgentStatus::Failed
                                }),
                                |this, err| {
                                    this.child(
                                        div()
                                            .px(theme.spacing.s8)
                                            .py(theme.spacing.s4)
                                            .text_size(theme.font_sizes.fs_12)
                                            .text_color(theme.red)
                                            .line_clamp(3)
                                            .child(t!("overlay-peek-error", error = err)),
                                    )
                                },
                            ),
                    ),
            )
            .child(Scrollbar::vertical(
                ("peek-scrollbar", entity_id),
                self.scroll_handle.clone(),
            ));

        let footer: AnyElement = if self.steer_open {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s6)
                .px(theme.spacing.s8)
                .py(theme.spacing.s8)
                .child(div().flex_1().min_w_0().child(self.steer_input.clone()))
                .child(
                    Button::new(
                        ("peek-steer-send", entity_id),
                        t!("overlay-peek-button-send"),
                    )
                    .primary()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        let text = this.steer_input.read(cx).text().to_owned();
                        this.submit_steer(&text, window, cx);
                    })),
                )
                .child(
                    Button::new(
                        ("peek-steer-cancel", entity_id),
                        t!("overlay-peek-button-cancel"),
                    )
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_steer(window, cx);
                    })),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(theme.spacing.s6)
                .px(theme.spacing.s12)
                .py(theme.spacing.s8)
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(if live { theme.green } else { theme.fg_faint })
                        .child(if live {
                            t!("overlay-peek-status-live")
                        } else {
                            t!("overlay-peek-status-readonly")
                        }),
                )
                .child(div().flex_1())
                .when(live, |this| {
                    this.child(
                        Button::new(("peek-steer", entity_id), t!("overlay-peek-button-steer"))
                            .ghost()
                            .small()
                            .leading_icon(messages_icon(theme.fg_dim, px(12.0)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_steer(window, cx);
                            })),
                    )
                    .child(
                        Button::new(("peek-stop", entity_id), t!("overlay-peek-button-stop"))
                            .ghost()
                            .small()
                            .leading_icon(stop_icon(theme.red, px(12.0)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.stop_agent(window, cx);
                            })),
                    )
                })
                .child(
                    Button::new(("peek-open", entity_id), t!("overlay-peek-button-open"))
                        .small()
                        .trailing_icon(arrow_up_right_icon(theme.fg, px(12.0)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_detail(window, cx);
                        })),
                )
                .into_any_element()
        };

        div()
            .id(("agent-peek-body", entity_id))
            .key_context(AGENT_PEEK_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .w(px(peek_w))
            .child(header)
            .when(!self.data.task.trim().is_empty(), |this| {
                this.child(task_line)
            })
            .child(transcript_area)
            .child(footer)
            .into_any_element()
    }
}
