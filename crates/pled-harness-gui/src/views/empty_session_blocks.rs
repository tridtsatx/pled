//! Section blocks for [`super::EmptySessionView`]: context files, recent sessions,
//! and shortcut pills.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, px};
use pled_harness_i18n::t;

use crate::icons::{file_text_icon, folder_open_icon};
use crate::theme::Theme;
use crate::widgets::{Button, KbdGroup, Spoiler, spoiler_seed, spoiler_width_px};

use super::empty_session::{EmptySessionEvent, EmptySessionView};

pub(super) fn render_context_block(
    view: &EmptySessionView,
    theme: &Theme,
    cx: &mut Context<EmptySessionView>,
) -> AnyElement {
    let rows: Vec<AnyElement> = view
        .input
        .context_files
        .iter()
        .enumerate()
        .map(|(ix, entry)| {
            let path = entry.path.clone();
            let icon = if entry.is_dir {
                folder_open_icon(theme.fg_faint, px(14.0)).into_any_element()
            } else {
                file_text_icon(theme.fg_faint, px(14.0)).into_any_element()
            };

            div()
                .id(("es-ctx-file", ix))
                .cursor_pointer()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s8)
                .min_h(px(26.0))
                .px(theme.spacing.s4)
                .rounded(theme.radii.sm)
                .hover(|s| s.bg(theme.hover))
                .on_click(cx.listener(move |_this, _, _window, cx| {
                    cx.emit(EmptySessionEvent::OpenContextFile(path.clone()));
                }))
                .child(icon)
                .child(
                    div()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg)
                        .child(entry.path.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .truncate()
                        .child(entry.description.clone()),
                )
                .into_any_element()
        })
        .collect();

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s4)
        .child(section_label(
            t!("settings-empty-session-context-heading"),
            theme,
        ))
        .when(rows.is_empty(), |this| {
            this.child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_faint)
                    .child(t!("settings-empty-session-context-none-hint")),
            )
        })
        .when(!rows.is_empty(), |this| {
            this.child(div().flex().flex_col().gap(theme.spacing.s2).children(rows))
        })
        .into_any_element()
}

pub(super) fn render_recent_block(
    view: &EmptySessionView,
    theme: &Theme,
    cx: &mut Context<EmptySessionView>,
) -> Option<AnyElement> {
    if view.input.recent_sessions.is_empty() {
        return None;
    }
    let rows = view
        .input
        .recent_sessions
        .iter()
        .enumerate()
        .map(|(ix, sess)| {
            let id = sess.id.clone();
            div()
                .id(("es-recent", ix))
                .cursor_pointer()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s8)
                .min_h(px(26.0))
                .px(theme.spacing.s4)
                .rounded(theme.radii.sm)
                .hover(|s| s.bg(theme.hover))
                .on_click(cx.listener(move |_this, _, _window, cx| {
                    cx.emit(EmptySessionEvent::OpenSession(id.clone()));
                }))
                .child({
                    let title_el = div()
                        .flex_1()
                        .min_w_0()
                        .text_size(theme.font_sizes.fs_13)
                        .text_color(theme.fg)
                        .truncate()
                        .child(sess.title.clone());
                    if sess.spoilered {
                        let seed = spoiler_seed(sess.id.as_str());
                        let width = spoiler_width_px(sess.title.chars().count(), seed);
                        Spoiler::new(
                            SharedString::from(format!(
                                "empty-recent-spoiler-{}",
                                sess.id.as_str()
                            )),
                            seed,
                            width,
                            px(14.0),
                            theme.fg,
                            title_el,
                        )
                        .fill_width(true)
                        .into_any_element()
                    } else {
                        title_el.into_any_element()
                    }
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child(sess.age.clone()),
                )
        });

    Some(
        div()
            .flex()
            .flex_col()
            .gap(theme.spacing.s4)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(section_label(
                        t!("settings-empty-session-recent-heading"),
                        theme,
                    ))
                    .child(
                        Button::new(
                            "es-all-sessions",
                            t!("settings-empty-session-recent-all-button"),
                        )
                        .ghost()
                        .small()
                        .on_click(cx.listener(|_this, _, _window, cx| {
                            cx.emit(EmptySessionEvent::BrowseSessions);
                        })),
                    ),
            )
            .child(div().flex().flex_col().gap(theme.spacing.s2).children(rows))
            .into_any_element(),
    )
}

pub(super) fn render_shortcuts_block(
    view: &EmptySessionView,
    theme: &Theme,
    cx: &mut Context<EmptySessionView>,
) -> Option<AnyElement> {
    if view.input.shortcuts.is_empty() {
        return None;
    }
    let pills = view.input.shortcuts.iter().enumerate().map(|(ix, sc)| {
        let action = sc.action;
        div()
            .id(("es-shortcut", ix))
            .cursor_pointer()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s6)
            .px(theme.spacing.s6)
            .py(theme.spacing.s4)
            .rounded(theme.radii.sm)
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg_dim)
            .hover(|s| s.bg(theme.hover).text_color(theme.fg_strong))
            .on_click(cx.listener(move |_this, _, _window, cx| {
                cx.emit(EmptySessionEvent::TriggerShortcut(action));
            }))
            .child(KbdGroup::new(sc.keys.iter().cloned()))
            .child(sc.label.clone())
    });

    Some(
        div()
            .flex()
            .flex_col()
            .gap(theme.spacing.s6)
            .child(section_label(
                t!("settings-empty-session-shortcuts-heading"),
                theme,
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .children(pills),
            )
            .into_any_element(),
    )
}

fn section_label(text: String, theme: &Theme) -> AnyElement {
    div()
        .text_size(theme.font_sizes.fs_11)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.fg_dim)
        .child(text)
        .into_any_element()
}
