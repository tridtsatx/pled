//! Individual activity rail cards: Plan, Agents (with Peek), and Background tasks.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, Bounds, FontWeight, Pixels, SharedString, canvas, div, px};
use pled_harness_app::state::RailState;
use pled_harness_app::state::is_sidekick;
use pled_harness_app::state::wait::PendingWait;
use pled_harness_i18n::t;
use pled_harness_types::{
    AgentId, AgentInfo, AgentStatus, ModelInfo, PlanStatus, TaskId, TaskInfo, TaskStatus,
};

use crate::format::main_agent_activity_label;
use crate::icons::{check_icon, circle_icon, eye_icon, x_icon};
use crate::overlays::peek::agent_works;
use crate::theme::ActiveTheme as _;
use crate::transcript::tools::format_duration_ms;
use crate::widgets::activity::{spinner, spinner_if};
use crate::widgets::progress_bar::progress_bar;
use crate::widgets::{Button, ButtonSize, ButtonVariant, Card, Chip, ChipTone, IconButton};

use super::layout::{RailCollapsed, RailDetail};
use super::rail_task_meter::task_meter;
use super::sidekick_card::{FUSION_TAG, card_title, ordered_agents, sidekick_line};
use super::{UiArg2Callback, UiArgCallback};

/// Makes the rail's cards remember being collapsed in the shell (see [`RailCollapsed`]):
/// every card is built through it, controlled by the shell's set.
pub(super) struct CardToggle<'a> {
    collapsed: &'a RailCollapsed,
    on_toggle: &'a UiArg2Callback<&'static str, bool>,
}

impl<'a> CardToggle<'a> {
    pub(super) fn new(
        collapsed: &'a RailCollapsed,
        on_toggle: &'a UiArg2Callback<&'static str, bool>,
    ) -> Self {
        Self {
            collapsed,
            on_toggle,
        }
    }

    pub(super) fn card(&self, id: &'static str, title: impl Into<SharedString>) -> Card {
        let on_toggle = self.on_toggle.clone();
        Card::new(id, title)
            .open(self.collapsed.is_open(id))
            .on_toggle(move |open, window, cx| on_toggle(id, open, window, cx))
    }
}

/// A plan item spins only while it is active and something is live (a turn, a running
/// background task, a live agent): one the model left "in progress" before everything
/// went quiet stays still, as a plain marker rather than a frozen spinner frame.
pub(super) fn plan_item_animates(status: PlanStatus, turn_active: bool) -> bool {
    turn_active && status == PlanStatus::Active
}

/// One line of plan text; the item's status icon is centered in a box this tall.
const PLAN_LINE_H: Pixels = px(18.0);

pub(super) fn render_plan_card(
    rail: &RailState,
    turn_active: bool,
    toggle: &CardToggle<'_>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let count = format!("{}/{}", rail.plan.done(), rail.plan.total());
    let has_live_work = turn_active
        || rail.tasks.iter().any(|t| t.status == TaskStatus::Running)
        || rail.has_live_agents();

    toggle
        .card("rail-card-plan", t!("shell-rail-card-plan"))
        .count(count)
        .body_padding(theme.spacing.s8)
        .child(div().flex().flex_col().gap(theme.spacing.s4).children(
            rail.plan.items.iter().enumerate().map(|(ix, item)| {
                let (icon_el, text_color): (AnyElement, _) = match item.status {
                    PlanStatus::Done => (
                        check_icon(theme.green, px(12.0)).into_any_element(),
                        theme.fg_dim,
                    ),
                    PlanStatus::Active => (
                        if plan_item_animates(item.status, has_live_work) {
                            spinner(("rail-plan-spinner", ix), theme.accent, px(11.0))
                                .into_any_element()
                        } else {
                            circle_icon(theme.accent, px(11.0)).into_any_element()
                        },
                        theme.fg_strong,
                    ),
                    PlanStatus::Pending => (
                        circle_icon(theme.fg_faint, px(11.0)).into_any_element(),
                        theme.fg,
                    ),
                    PlanStatus::Cancelled => (
                        x_icon(theme.fg_faint, px(11.0)).into_any_element(),
                        theme.fg_faint,
                    ),
                };
                // The icon sits in a box one text line tall and is centered there, so a
                // wrapped item keeps its marker on the first line whatever the icon's size.
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(theme.spacing.s6)
                    .child(
                        div()
                            .h(PLAN_LINE_H)
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .child(icon_el),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme.font_sizes.fs_12)
                            .line_height(PLAN_LINE_H)
                            .text_color(text_color)
                            .child(item.content.clone()),
                    )
                    .when_some(item.progress, |d, pct| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .line_height(PLAN_LINE_H)
                                .text_color(theme.fg_faint)
                                .child(format!("{pct}%")),
                        )
                    })
            }),
        ))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_agents_card(
    toggle: &CardToggle<'_>,
    rail: &RailState,
    models: &[ModelInfo],
    provider_wait: Option<&PendingWait>,
    phase_elapsed_ms: u64,
    turn_elapsed_ms: Option<u64>,
    turn_active: bool,
    now_ms: u64,
    active_detail: Option<&RailDetail>,
    peek_anchors: Rc<RefCell<HashMap<AgentId, Bounds<Pixels>>>>,
    on_open_detail: UiArgCallback<RailDetail>,
    on_peek_agent: UiArgCallback<AgentId>,
    on_load_agents: super::UiCallback,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let live_count = rail.agents.iter().filter(|a| a.status.is_active()).count();
    let count = if live_count > 0 {
        t!("shell-rail-agents-active", count = live_count)
    } else {
        format!("{}", rail.agents.len())
    };

    toggle
        .card("rail-card-agents", t!("shell-rail-card-agents"))
        .count(count)
        .body_padding(theme.spacing.s6)
        .child(div().flex().flex_col().gap(theme.spacing.s4).children(
            ordered_agents(&rail.agents).into_iter().map(|agent| {
                render_agent_row(
                    agent,
                    models,
                    provider_wait,
                    phase_elapsed_ms,
                    turn_elapsed_ms,
                    turn_active,
                    now_ms,
                    matches!(active_detail, Some(RailDetail::Agent(id)) if id == &agent.id),
                    peek_anchors.clone(),
                    on_open_detail.clone(),
                    on_peek_agent.clone(),
                    cx,
                )
            }),
        ))
        .when(rail.has_more_agents(), |card| {
            card.child(
                Button::new("rail-more-agents", t!("shell-rail-more-agents"))
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, window, cx| on_load_agents(window, cx)),
            )
        })
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_agent_row(
    agent: &AgentInfo,
    models: &[ModelInfo],
    provider_wait: Option<&PendingWait>,
    phase_elapsed_ms: u64,
    turn_elapsed_ms: Option<u64>,
    turn_active: bool,
    now_ms: u64,
    selected: bool,
    peek_anchors: Rc<RefCell<HashMap<AgentId, Bounds<Pixels>>>>,
    on_open_detail: UiArgCallback<RailDetail>,
    on_peek_agent: UiArgCallback<AgentId>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let is_sub = !agent.id.is_main();
    let sidekick = is_sidekick(agent);
    let agent_id = agent.id.clone();
    let peek_id = agent.id.clone();
    let anchor_id = agent.id.clone();
    // The main agent lives as long as the session: its clock is the running
    // turn's, not the session's age. Subagents show their own lifetime.
    let dur = if is_sub {
        format_duration_ms(agent.duration_ms(now_ms))
    } else {
        turn_elapsed_ms.map(format_duration_ms).unwrap_or_default()
    };

    let status_el: AnyElement = match agent.status {
        AgentStatus::Thinking | AgentStatus::RunningTool => spinner_if(
            SharedString::from(format!("rail-agent-spin-{}", agent.id.as_str())),
            agent_works(agent, turn_active),
            theme.accent,
            px(12.0),
        ),
        AgentStatus::WaitingApproval | AgentStatus::WaitingParent => div()
            .flex_shrink_0()
            .size(px(7.0))
            .rounded_full()
            .bg(theme.yellow)
            .into_any_element(),
        AgentStatus::Finished => check_icon(theme.green, px(12.0)).into_any_element(),
        AgentStatus::Failed => x_icon(theme.red, px(12.0)).into_any_element(),
        AgentStatus::Stopped => x_icon(theme.fg_faint, px(12.0)).into_any_element(),
        AgentStatus::Idle => circle_icon(theme.fg_faint, px(10.0)).into_any_element(),
    };

    div()
        .id(SharedString::from(format!(
            "rail-agent-{}",
            agent.id.as_str()
        )))
        .pl(if is_sub {
            theme.spacing.s16
        } else {
            theme.spacing.s6
        })
        .pr(theme.spacing.s6)
        .py(theme.spacing.s6)
        .rounded(theme.radii.sm)
        .bg(if selected {
            theme.sel
        } else {
            gpui::transparent_black()
        })
        .hover(|s| s.bg(if selected { theme.sel } else { theme.hover }))
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            on_open_detail(RailDetail::Agent(agent_id.clone()), window, cx);
        })
        .flex()
        .flex_col()
        .gap(theme.spacing.s2)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(theme.spacing.s6)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(theme.spacing.s6)
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .h(px(18.0))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .child(status_el),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap_x(theme.spacing.s6)
                                .gap_y(theme.spacing.s2)
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .min_w_0()
                                        .max_w_full()
                                        .truncate()
                                        .text_size(theme.font_sizes.fs_12)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.fg_strong)
                                        .child(card_title(agent)),
                                )
                                .when(sidekick, |this| {
                                    this.child(Chip::new(FUSION_TAG).tone(ChipTone::Accent))
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s4)
                        .flex_shrink_0()
                        .child(
                            div()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_faint)
                                .child(dur),
                        )
                        .when(is_sub, |d| {
                            d.child(
                                div()
                                    .relative()
                                    .child(
                                        IconButton::new(
                                            SharedString::from(format!(
                                                "rail-agent-peek-{}",
                                                peek_id.as_str()
                                            )),
                                            eye_icon(theme.fg_dim, px(12.0)),
                                        )
                                        .small()
                                        .on_click(
                                            move |_, window, cx| {
                                                cx.stop_propagation();
                                                on_peek_agent(peek_id.clone(), window, cx);
                                            },
                                        ),
                                    )
                                    .child(
                                        canvas(
                                            move |bounds, _window, _cx| {
                                                peek_anchors
                                                    .borrow_mut()
                                                    .insert(anchor_id.clone(), bounds);
                                            },
                                            |_, _, _, _| {},
                                        )
                                        .absolute()
                                        .inset_0(),
                                    ),
                            )
                        }),
                ),
        )
        .when_some(
            if sidekick {
                Some(sidekick_line(agent, models))
            } else {
                main_agent_activity_label(agent, provider_wait, phase_elapsed_ms)
            },
            |this, act| {
                this.child(
                    div()
                        .pl(px(18.0))
                        .truncate()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_dim)
                        .child(act),
                )
            },
        )
        .into_any_element()
}

pub(super) fn render_background_card(
    rail: &RailState,
    active_detail: Option<&RailDetail>,
    on_open_detail: UiArgCallback<RailDetail>,
    toggle: &CardToggle<'_>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let tasks: Vec<&TaskInfo> = rail.tasks.iter().filter(|t| t.backgrounded).collect();
    let count = format!("{}", tasks.len());

    toggle
        .card("rail-card-background", t!("shell-rail-card-background"))
        .count(count)
        .body_padding(theme.spacing.s6)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(theme.spacing.s4)
                .children(tasks.into_iter().map(|task| {
                    let selected =
                        matches!(active_detail, Some(RailDetail::Task(id)) if id == &task.id);
                    render_task_row(task, selected, on_open_detail.clone(), cx)
                })),
        )
        .into_any_element()
}

fn render_task_row(
    task: &TaskInfo,
    selected: bool,
    on_open_detail: UiArgCallback<RailDetail>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let task_id: TaskId = task.id.clone();
    let status_el: AnyElement = match task.status {
        // A running task animates so the rail reads alive; the spinner unmounts the
        // moment the task is terminal, so nothing keeps redrawing afterwards.
        TaskStatus::Running => spinner(
            SharedString::from(format!("rail-task-spin-{}", task.id.as_str())),
            theme.accent,
            px(12.0),
        )
        .into_any_element(),
        TaskStatus::Completed => check_icon(theme.green, px(12.0)).into_any_element(),
        TaskStatus::Failed => x_icon(theme.red, px(12.0)).into_any_element(),
        TaskStatus::Killed => x_icon(theme.yellow, px(12.0)).into_any_element(),
    };
    let meter = task_meter(task);
    let tail = meter.label().to_owned();

    div()
        .id(SharedString::from(format!(
            "rail-task-{}",
            task.id.as_str()
        )))
        .px(theme.spacing.s6)
        .py(theme.spacing.s6)
        .rounded(theme.radii.sm)
        .bg(if selected {
            theme.sel
        } else {
            gpui::transparent_black()
        })
        .hover(|s| s.bg(if selected { theme.sel } else { theme.hover }))
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            on_open_detail(RailDetail::Task(task_id.clone()), window, cx);
        })
        .flex()
        .flex_col()
        .gap(theme.spacing.s4)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(theme.spacing.s6)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s6)
                        .min_w_0()
                        .flex_1()
                        .child(status_el)
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_12)
                                .text_color(theme.fg)
                                .child(crate::transcript::cells::single_line_label(&task.label)),
                        ),
                )
                .when(!tail.is_empty(), |this| {
                    this.child(
                        div()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(if task.status == TaskStatus::Failed {
                                theme.red
                            } else {
                                theme.fg_dim
                            })
                            .child(tail),
                    )
                }),
        )
        // Known percent: a thin determinate bar under the row. It changes only
        // when the task info does; indeterminate states draw none.
        .when_some(meter.fraction(), |this, fraction| {
            this.child(progress_bar(fraction, cx))
        })
        .into_any_element()
}
