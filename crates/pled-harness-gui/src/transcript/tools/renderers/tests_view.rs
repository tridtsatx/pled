//! Renderer for `cargo test`, `cargo nextest`, `pytest`, `vitest`, and `jest` views.

use std::collections::HashSet;

use gpui::prelude::*;
use gpui::{AnyElement, App, ElementId, Entity, FontWeight, Hsla, Window, div, px};
use pled_harness_i18n::t;

use crate::icons::{check_icon, chevron_icon, minus_circle_icon, x_icon};
use crate::theme::ActiveTheme as _;
use crate::widgets::{Chip, ChipTone};

use super::super::ansi::MAX_EXPANDED_LINES;
use super::super::parsers::{TestCaseStatus, TestFailure, TestGroup, TestRunView};
use super::{stat_badge, summary_bar, truncated_notice};

struct OpenGroupsState(HashSet<usize>);

pub(super) fn render_tests_view(
    id: &ElementId,
    v: &TestRunView,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme().clone();
    let total_cases: usize = v.groups.iter().map(|g| g.total_count).sum();
    let auto_open = total_cases <= 16;

    let groups_state = window.use_keyed_state((id.clone(), "test-groups"), cx, |_, _| {
        let mut set = HashSet::new();
        for (ix, g) in v.groups.iter().enumerate() {
            if auto_open || g.failed_count > 0 {
                set.insert(ix);
            }
        }
        OpenGroupsState(set)
    });
    let open_set = groups_state.read(cx).0.clone();

    let mut left = vec![stat_badge(
        check_icon(theme.green, px(14.0)),
        t!("transcript-tests-passed", count = v.passed),
        theme.green,
        cx,
    )];
    if v.failed > 0 {
        left.push(stat_badge(
            x_icon(theme.red, px(14.0)),
            t!("transcript-tests-failed", count = v.failed),
            theme.red,
            cx,
        ));
    }
    if v.ignored > 0 {
        left.push(stat_badge(
            minus_circle_icon(theme.fg_dim, px(14.0)),
            t!("transcript-tests-ignored", count = v.ignored),
            theme.fg_dim,
            cx,
        ));
    }
    if v.truncated {
        left.push(
            Chip::new(t!("transcript-chip-truncated"))
                .tone(ChipTone::Yellow)
                .into_any_element(),
        );
    }

    let meta_text = match &v.duration {
        Some(dur) => format!("{} · {dur}", v.runner),
        None => v.runner.clone(),
    };
    let right = vec![
        div()
            .font_family(theme.fonts.mono.clone())
            .text_size(theme.font_sizes.fs_11)
            .text_color(theme.fg_faint)
            .child(meta_text)
            .into_any_element(),
    ];

    let mut row_budget = MAX_EXPANDED_LINES;
    let mut failure_cards = Vec::new();
    for fail in &v.failures {
        if row_budget == 0 {
            break;
        }
        failure_cards.push(render_test_failure(fail, &mut row_budget, cx));
    }

    let mut group_els = Vec::new();
    let mut hidden_groups = 0usize;
    for (ix, group) in v.groups.iter().enumerate() {
        if row_budget == 0 {
            hidden_groups += 1;
            continue;
        }
        row_budget = row_budget.saturating_sub(1);
        let is_open = open_set.contains(&ix);
        group_els.push(render_test_group(
            id,
            ix,
            group,
            is_open,
            &mut row_budget,
            groups_state.clone(),
            cx,
        ));
    }

    div()
        .flex()
        .flex_col()
        .w_full()
        .child(summary_bar(left, right, cx))
        .when(!failure_cards.is_empty(), |this| {
            this.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s8)
                    .px(theme.spacing.s8)
                    .pt(theme.spacing.s8)
                    .children(failure_cards),
            )
        })
        .when(!group_els.is_empty(), |this| {
            this.child(
                div()
                    .flex()
                    .flex_col()
                    .p(theme.spacing.s4)
                    .children(group_els),
            )
        })
        .when(hidden_groups > 0, |this| {
            this.child(truncated_notice(
                t!("transcript-tests-groups-omitted", count = hidden_groups),
                cx,
            ))
        })
        .into_any_element()
}

fn render_test_failure(fail: &TestFailure, budget: &mut usize, cx: &App) -> AnyElement {
    let theme = cx.theme().clone();
    let mut msg_lines = Vec::new();
    for line in &fail.message {
        if *budget == 0 {
            break;
        }
        *budget = budget.saturating_sub(1);
        msg_lines.push(line.as_str());
    }
    let msg_text = msg_lines.join("\n");

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s6)
        .px(theme.spacing.s12)
        .py(theme.spacing.s8)
        .rounded(theme.radii.sm)
        .border(theme.borders.thin)
        .border_color(theme.red.opacity(0.35))
        .bg(theme.red_soft)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(theme.spacing.s8)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s6)
                        .min_w_0()
                        .child(x_icon(theme.red, px(13.0)))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_12)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.fg_strong)
                                .child(fail.name.clone()),
                        ),
                )
                .when_some(fail.location.clone(), |this, loc| {
                    this.child(
                        div()
                            .flex_shrink_0()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(loc),
                    )
                }),
        )
        .when(fail.expected.is_some() || fail.received.is_some(), |this| {
            this.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s2)
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_12)
                    .when_some(fail.expected.clone(), |el, exp| {
                        el.child(expect_row(
                            t!("transcript-tests-expected"),
                            exp,
                            theme.green,
                            cx,
                        ))
                    })
                    .when_some(fail.received.clone(), |el, recv| {
                        el.child(expect_row(
                            t!("transcript-tests-received"),
                            recv,
                            theme.red,
                            cx,
                        ))
                    }),
            )
        })
        .when(!msg_text.is_empty(), |this| {
            this.child(
                div()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg)
                    .child(msg_text),
            )
        })
        .into_any_element()
}

fn expect_row(label: String, value: String, color: Hsla, cx: &App) -> AnyElement {
    let theme = cx.theme().clone();
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(theme.spacing.s12)
        .child(
            div()
                .w(px(64.0))
                .flex_shrink_0()
                .text_color(theme.fg_dim)
                .child(label),
        )
        .child(div().min_w_0().flex_1().text_color(color).child(value))
        .into_any_element()
}

fn render_test_group(
    parent_id: &ElementId,
    ix: usize,
    group: &TestGroup,
    is_open: bool,
    budget: &mut usize,
    state: Entity<OpenGroupsState>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme().clone();
    let has_tests = !group.tests.is_empty();
    let count_text = if group.failed_count > 0 {
        t!(
            "transcript-tests-group-counts",
            failed = group.failed_count,
            passed = group.passed_count
        )
    } else {
        t!("transcript-tests-passed", count = group.passed_count)
    };
    let count_color = if group.failed_count > 0 {
        theme.red
    } else {
        theme.fg_dim
    };

    let mut test_els = Vec::new();
    if is_open && has_tests {
        for tc in &group.tests {
            if *budget == 0 {
                break;
            }
            *budget = budget.saturating_sub(1);
            let (icon, text_color) = match tc.status {
                TestCaseStatus::Passed => (
                    check_icon(theme.green, px(12.0)).into_any_element(),
                    theme.fg_dim,
                ),
                TestCaseStatus::Failed => (
                    x_icon(theme.red, px(12.0)).into_any_element(),
                    theme.fg_strong,
                ),
                TestCaseStatus::Ignored => (
                    minus_circle_icon(theme.fg_faint, px(12.0)).into_any_element(),
                    theme.fg_faint,
                ),
            };
            test_els.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s6)
                    .min_h(px(22.0))
                    .min_w_0()
                    .max_w_full()
                    .overflow_hidden()
                    .child(icon)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(text_color)
                            .child(tc.name.clone()),
                    )
                    .into_any_element(),
            );
        }
    }

    div()
        .flex()
        .flex_col()
        .child(
            div()
                .id((parent_id.clone(), format!("tg-{ix}")))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(theme.spacing.s8)
                .min_h(px(26.0))
                .px(theme.spacing.s8)
                .rounded(theme.radii.sm)
                .when(has_tests, |this| {
                    this.cursor_pointer().hover(|s| s.bg(theme.hover)).on_click(
                        move |_ev, _win, cx| {
                            state.update(cx, |st, cx| {
                                if !st.0.remove(&ix) {
                                    st.0.insert(ix);
                                }
                                cx.notify();
                            });
                        },
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s8)
                        .min_w_0()
                        .flex_1()
                        .child(if has_tests {
                            chevron_icon(is_open, theme.fg_faint, px(12.0)).into_any_element()
                        } else {
                            div().w(px(12.0)).flex_shrink_0().into_any_element()
                        })
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_12)
                                .text_color(theme.fg)
                                .child(group.name.clone()),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(count_color)
                        .child(count_text),
                ),
        )
        .when(is_open && !test_els.is_empty(), |this| {
            this.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_x(theme.spacing.s16)
                    .pl(px(28.0))
                    .pr(theme.spacing.s8)
                    .pb(theme.spacing.s6)
                    .children(test_els),
            )
        })
        .into_any_element()
}
