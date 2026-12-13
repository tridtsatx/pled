//! Preview pane and footer rendering for [`super::SessionSwitcher`].

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, px};
use pled_harness_i18n::t;

use crate::icons::git_branch_icon;
use crate::theme::Theme;
use crate::widgets::{Button, Kbd};

use super::SessionSwitcher;

impl SessionSwitcher {
    pub(super) fn render_preview_pane(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let entity_id = cx.entity_id();
        let Some(entry) = self.selected_entry() else {
            return div()
                .w(px(300.0))
                .flex_shrink_0()
                .p(theme.spacing.s16)
                .border_l(theme.borders.thin)
                .border_color(theme.line)
                .bg(theme.bg_side)
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_faint)
                .child(t!("overlay-sessions-preview-none"))
                .into_any_element();
        };

        let title = entry.meta.title();
        let project = entry.display_project();
        let model_name = entry.meta.model.display_name();
        let effort_label = entry.meta.effort.as_str();
        let confirm_armed = self.confirm_delete.as_ref() == Some(&entry.meta.id);
        let id_switch = entry.meta.id.clone();
        let id_rename = entry.meta.id.clone();
        let title_rename = title.clone();
        let id_delete = entry.meta.id.clone();
        let is_current = entry.is_current;

        let messages: Vec<SharedString> = if !entry.last_messages.is_empty() {
            entry.last_messages.clone()
        } else if let Some(first) = &entry.meta.first_prompt {
            vec![SharedString::from(first.clone())]
        } else {
            Vec::new()
        };

        div()
            .id(("ss-preview", entity_id))
            .w(px(310.0))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .justify_between()
            .gap(theme.spacing.s12)
            .p(theme.spacing.s16)
            .border_l(theme.borders.thin)
            .border_color(theme.line)
            .bg(theme.bg_side)
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s8)
                    .child(
                        div()
                            .text_size(theme.font_sizes.fs_14)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.fg_strong)
                            .child(title),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(theme.spacing.s4)
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.fg_dim)
                            .when_some(entry.meta.git_branch.clone(), |this, branch| {
                                this.child(git_branch_icon(theme.fg_dim, px(13.0)))
                                    .child(branch)
                                    .child("·")
                            })
                            .child(div().min_w_0().truncate().child(project)),
                    )
                    .child(
                        div()
                            .mt(theme.spacing.s6)
                            .text_size(theme.font_sizes.fs_12)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.fg_dim)
                            .child(t!("overlay-sessions-preview-last-messages")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(theme.spacing.s6)
                            .p(theme.spacing.s8)
                            .rounded(theme.radii.sm)
                            .bg(theme.surface)
                            .border(theme.borders.thin)
                            .border_color(theme.line)
                            .when(messages.is_empty(), |this| {
                                this.child(
                                    div()
                                        .text_size(theme.font_sizes.fs_12)
                                        .text_color(theme.fg_faint)
                                        .child(t!("overlay-sessions-preview-no-messages")),
                                )
                            })
                            .children(messages.into_iter().take(4).map(|msg| {
                                div()
                                    .text_size(theme.font_sizes.fs_12)
                                    .line_height(px(17.0))
                                    .text_color(theme.fg)
                                    .line_clamp(3)
                                    .child(msg)
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(theme.spacing.s4)
                            .mt(theme.spacing.s6)
                            .child(kv_row(
                                t!("overlay-sessions-preview-model"),
                                format!("{model_name} · {effort_label}"),
                                true,
                                theme,
                            ))
                            .when_some(entry.turns, |this, turns| {
                                this.child(kv_row(
                                    t!("overlay-sessions-preview-turns"),
                                    turns.to_string(),
                                    true,
                                    theme,
                                ))
                            })
                            .when_some(entry.cost_label(), |this, cost| {
                                this.child(kv_row(
                                    t!("overlay-sessions-preview-spent"),
                                    cost,
                                    true,
                                    theme,
                                ))
                            })
                            .child(kv_row(
                                t!("overlay-sessions-preview-state"),
                                entry.status.label(),
                                false,
                                theme,
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.spacing.s6)
                    .pt(theme.spacing.s8)
                    .border_t(theme.borders.thin)
                    .border_color(theme.line)
                    .child(
                        Button::new(
                            ("ss-preview-open", entity_id),
                            t!("overlay-sessions-button-switch"),
                        )
                        .primary()
                        .small()
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.switch_to(id_switch.clone(), window, cx);
                            },
                        )),
                    )
                    .child(
                        Button::new(
                            ("ss-preview-rename", entity_id),
                            t!("overlay-sessions-button-rename"),
                        )
                        .small()
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.begin_rename(id_rename.clone(), &title_rename, window, cx);
                            },
                        )),
                    )
                    .when(!is_current, |this| {
                        this.child(
                            Button::new(
                                ("ss-preview-delete", entity_id),
                                if confirm_armed {
                                    t!("overlay-sessions-button-confirm-delete")
                                } else {
                                    t!("overlay-sessions-button-delete")
                                },
                            )
                            .danger()
                            .small()
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.request_delete(id_delete.clone(), is_current, window, cx);
                                },
                            )),
                        )
                    }),
            )
            .into_any_element()
    }
}

fn kv_row(label: String, value: String, mono: bool, theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_baseline()
        .gap(theme.spacing.s8)
        .text_size(theme.font_sizes.fs_12)
        .child(
            div()
                .w(px(64.0))
                .flex_shrink_0()
                .text_color(theme.fg_dim)
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(theme.fg)
                .when(mono, |this| this.font_family(theme.fonts.mono.clone()))
                .truncate()
                .child(value),
        )
        .into_any_element()
}

pub(super) fn render_sessions_footer(theme: &Theme) -> AnyElement {
    let hint = |keys: &'static str, label: String| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s4)
            .child(Kbd::literal(keys))
            .child(label)
    };

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(theme.spacing.s12)
        .min_h(px(36.0))
        .px(theme.spacing.s12)
        .py(theme.spacing.s6)
        .border_t(theme.borders.thin)
        .border_color(theme.line)
        .text_size(theme.font_sizes.fs_11)
        .text_color(theme.fg_faint)
        .child(hint("↑↓", t!("overlay-sessions-hint-move")))
        .child(hint("Enter", t!("overlay-sessions-hint-switch")))
        .child(hint("Ctrl+N", t!("overlay-sessions-hint-new")))
        .child(hint("F2", t!("overlay-sessions-hint-rename")))
        .child(hint("Ctrl+D", t!("overlay-sessions-hint-delete")))
        .child(hint("Esc", t!("overlay-sessions-hint-close")))
        .into_any_element()
}
