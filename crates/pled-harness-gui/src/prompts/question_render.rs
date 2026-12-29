//! Stateless render helpers for [`QuestionCard`](super::question::QuestionCard).

use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Entity, Window, div, px};
use pled_harness_i18n::t;
use pled_harness_types::{Question, QuestionAnswer, QuestionOption};

use crate::icons::check_icon;
use crate::theme::Theme;
use crate::widgets::{Chip, ChipTone};

use super::inline_input::InlineInput;

pub(super) fn render_progress_badge(
    step: usize,
    total: usize,
    theme: &Theme,
) -> Option<AnyElement> {
    (total > 1).then(|| {
        div()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s8)
            .child(
                div()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_dim)
                    .child(t!(
                        "overlay-question-progress",
                        current = step + 1,
                        total = total
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s4)
                    .children((0..total).map(|ix| {
                        let active = ix == step;
                        let done = ix < step;
                        div()
                            .w(px(14.0))
                            .h(px(4.0))
                            .rounded(theme.radii.xs)
                            .bg(if active {
                                theme.accent
                            } else if done {
                                theme.cyan
                            } else {
                                theme.line_strong
                            })
                    })),
            )
            .into_any_element()
    })
}

pub(super) fn render_option_row(
    index: usize,
    option: &QuestionOption,
    selected: bool,
    focused_row: bool,
    multi_select: bool,
    theme: &Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let row_border = if selected {
        theme.accent_line
    } else if focused_row {
        theme.line_strong
    } else {
        theme.surface
    };
    let row_bg = if selected {
        theme.sel
    } else if focused_row {
        theme.hover
    } else {
        theme.surface
    };

    let badge = if multi_select && selected {
        render_step_badge(
            true,
            theme,
            check_icon(theme.on_accent, px(12.0)).into_any_element(),
        )
    } else {
        render_step_badge(
            selected,
            theme,
            div().child(format!("{}", index + 1)).into_any_element(),
        )
    };

    let desc = (!option.description.trim().is_empty()).then(|| {
        div()
            .w_full()
            .min_w_0()
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg_dim)
            .child(option.description.clone())
    });

    div()
        .id(("question-opt", index))
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_start()
        .gap(theme.spacing.s12)
        .p(theme.spacing.s8)
        .rounded(theme.radii.sm)
        .border(theme.borders.thin)
        .border_color(row_border)
        .bg(row_bg)
        .when(!selected, |this| this.hover(|s| s.bg(theme.hover)))
        .on_click(on_click)
        .child(badge)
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
                        .flex_wrap()
                        .items_center()
                        .gap(theme.spacing.s8)
                        .child(
                            div()
                                .min_w_0()
                                .text_size(theme.font_sizes.fs_13)
                                .text_color(theme.fg_strong)
                                .child(option.label.clone()),
                        )
                        .when(option.recommended, |this| {
                            this.child(
                                Chip::new(t!("overlay-question-chip-suggested"))
                                    .tone(ChipTone::Accent),
                            )
                        }),
                )
                .children(desc),
        )
        .into_any_element()
}

pub(super) fn render_free_text_row(
    option_count: usize,
    active: bool,
    input: Entity<InlineInput>,
    theme: &Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let digit = if option_count < 9 {
        format!("{}", option_count + 1)
    } else {
        "•".to_string()
    };

    div()
        .id("question-opt-free-text")
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s12)
        .p(theme.spacing.s8)
        .rounded(theme.radii.sm)
        .border(theme.borders.thin)
        .border_color(if active {
            theme.accent_line
        } else {
            theme.surface
        })
        .bg(if active { theme.sel } else { theme.surface })
        .on_click(on_click)
        .child(render_step_badge(
            active,
            theme,
            div().child(digit).into_any_element(),
        ))
        .child(div().flex_1().min_w_0().child(input))
        .into_any_element()
}

pub(super) fn render_resolved_questions(
    questions: &[Question],
    summary: &[(String, QuestionAnswer)],
    theme: &Theme,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s4)
        .px(theme.spacing.s12)
        .py(theme.spacing.s8)
        .rounded(theme.radii.sm)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.surface)
        .children(
            questions
                .iter()
                .zip(summary.iter())
                .map(|(q, (prompt, answer))| {
                    let rendered = if answer.cancelled {
                        t!("overlay-question-dismissed")
                    } else {
                        answer.render(q).replace('\n', "; ")
                    };
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s8)
                        .text_size(theme.font_sizes.fs_12)
                        .child(check_icon(
                            if answer.cancelled {
                                theme.fg_dim
                            } else {
                                theme.green
                            },
                            px(14.0),
                        ))
                        .child(
                            div()
                                .min_w_0()
                                .text_color(theme.fg_dim)
                                .child(prompt.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(theme.fg_strong)
                                .child(rendered),
                        )
                }),
        )
        .into_any_element()
}

fn render_step_badge(active: bool, theme: &Theme, content: AnyElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .w(px(20.0))
        .h(px(20.0))
        .rounded(theme.radii.xs)
        .border(theme.borders.thin)
        .border_color(if active {
            theme.accent
        } else {
            theme.line_strong
        })
        .bg(if active {
            theme.accent
        } else {
            theme.surface_2
        })
        .font_family(theme.fonts.mono.clone())
        .text_size(theme.font_sizes.fs_11)
        .text_color(if active {
            theme.on_accent
        } else {
            theme.fg_dim
        })
        .child(content)
        .into_any_element()
}
