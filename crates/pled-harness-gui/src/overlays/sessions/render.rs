//! Header, session list rows, and root modal render for [`super::SessionSwitcher`].

use std::ops::Range;

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, FontWeight, MouseButton, Pixels, Render, SharedString, Window, deferred,
    div, px,
};
use pled_harness_i18n::t;

use crate::icons::{pause_alert_icon, pencil_icon, plus_icon, search_icon, trash_icon};
use crate::theme::{ActiveTheme as _, Theme};
use crate::widgets::activity::spinner;
use crate::widgets::{
    Button, ButtonVariant, Chip, ChipTone, IconButton, Scrollbar, Spoiler, spoiler_frame_driver,
    spoiler_seed, spoiler_width_px,
};

use super::super::common::{format_age_ago, highlighted_text, modal_dimensions};
use super::logic::{SessionEntry, SessionRowItem, SessionStatus};
use super::preview::render_sessions_footer;
use super::{SESSION_SWITCHER_KEY_CONTEXT, SessionSwitcher};

impl SessionSwitcher {
    fn render_sessions_header(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let entity_id = cx.entity_id();
        let session_count = self.selectable_rows.len();
        let count_label = t!("overlay-sessions-count", count = session_count);

        div()
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .gap(theme.spacing.s8)
            .h(px(46.0))
            .px(theme.spacing.s12)
            .border_b(theme.borders.thin)
            .border_color(theme.line)
            .child(search_icon(theme.fg_faint, px(16.0)))
            .child(div().flex_1().min_w_0().child(self.search_input.clone()))
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_faint)
                    .child(count_label),
            )
            .child(
                Button::new(("ss-new-btn", entity_id), t!("overlay-sessions-button-new"))
                    .small()
                    .leading_icon(plus_icon(theme.fg, px(12.0)))
                    .kbd("Ctrl+N")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.trigger_new_session(window, cx);
                    })),
            )
            .into_any_element()
    }

    fn render_sessions_list(
        &self,
        modal_max_h: Pixels,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entity_id = cx.entity_id();
        let mut selectable_cursor = 0usize;
        let list_children: Vec<AnyElement> = self
            .rows
            .iter()
            .enumerate()
            .map(|(row_ix, item)| match item {
                SessionRowItem::GroupHeader {
                    project_name,
                    project_path,
                } => div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .px(theme.spacing.s8)
                    .pt(if row_ix == 0 {
                        theme.spacing.s4
                    } else {
                        theme.spacing.s8
                    })
                    .pb(theme.spacing.s2)
                    .text_size(theme.font_sizes.fs_11)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.fg_dim)
                    .child(div().min_w_0().truncate().child(project_name.clone()))
                    .child(div().flex_1().min_w(theme.spacing.s4))
                    .child(
                        div()
                            .min_w_0()
                            .font_family(theme.fonts.mono.clone())
                            .font_weight(FontWeight::NORMAL)
                            .text_color(theme.fg_faint)
                            .truncate()
                            .child(project_path.clone()),
                    )
                    .into_any_element(),
                SessionRowItem::Session {
                    entry_index,
                    title_highlights,
                } => {
                    let pos = selectable_cursor;
                    selectable_cursor += 1;
                    self.render_session_row(row_ix, pos, *entry_index, title_highlights, theme, cx)
                }
            })
            .collect();

        let list_max_h = (f32::from(modal_max_h) - 94.0).clamp(160.0, 440.0);
        if list_children.is_empty() {
            let trimmed = self.query.trim();
            let msg = if trimmed.is_empty() {
                t!("overlay-sessions-empty")
            } else {
                t!("overlay-sessions-no-match", query = trimmed)
            };
            div()
                .flex_1()
                .p(theme.spacing.s16)
                .text_size(theme.font_sizes.fs_13)
                .text_color(theme.fg_dim)
                .child(msg)
                .into_any_element()
        } else {
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .min_h(px(0.0))
                .child(
                    div()
                        .id(("ss-scroll-list", entity_id))
                        .w_full()
                        .max_h(px(list_max_h))
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll_handle)
                        .child(
                            div()
                                .w_full()
                                .p(theme.spacing.s4)
                                .flex()
                                .flex_col()
                                .children(list_children),
                        ),
                )
                .child(Scrollbar::vertical(
                    ("ss-scrollbar", entity_id),
                    self.scroll_handle.clone(),
                ))
                .into_any_element()
        }
    }

    fn render_status_glyph(&self, entry: &SessionEntry, theme: &Theme) -> AnyElement {
        let slot = div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(16.0))
            .h(px(16.0))
            .flex_shrink_0();

        match entry.status {
            // The session's "working" status is the liveness flag.
            SessionStatus::Running => slot
                .child(spinner(
                    SharedString::from(format!("sessions-spin-{}", entry.meta.id.as_str())),
                    theme.accent,
                    px(13.0),
                ))
                .into_any_element(),
            SessionStatus::WaitingForInput => slot
                .child(pause_alert_icon(theme.yellow, px(13.0)))
                .into_any_element(),
            SessionStatus::Failed => slot
                .child(div().size(px(7.0)).rounded_full().bg(theme.red))
                .into_any_element(),
            SessionStatus::Idle => slot
                .child(div().size(px(6.0)).rounded_full().bg(theme.line_strong))
                .into_any_element(),
        }
    }

    fn render_session_row(
        &self,
        row_ix: usize,
        pos: usize,
        entry_index: usize,
        highlights: &[Range<usize>],
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(entry) = self.entries.get(entry_index) else {
            return div().into_any_element();
        };
        let selected = pos == self.selected_pos;
        let is_renaming = self.renaming_id.as_ref() == Some(&entry.meta.id);
        let confirm_armed = self.confirm_delete.as_ref() == Some(&entry.meta.id);
        let title = entry.meta.title();
        let age = format_age_ago(entry.meta.updated_at_ms, self.now_ms);

        let mut meta_parts = Vec::new();
        if !self.query.trim().is_empty() {
            meta_parts.push(entry.display_project());
        }
        meta_parts.push(entry.meta.model.display_name());
        if let Some(turns) = entry.turns {
            meta_parts.push(t!("overlay-sessions-turns", count = turns));
        }
        if let Some(cost) = entry.cost_label() {
            meta_parts.push(cost);
        }
        let meta_line = meta_parts.join(" · ");

        let title_row: AnyElement = if is_renaming {
            div()
                .flex_1()
                .min_w_0()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(self.rename_input.clone())
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s6)
                .min_w_0()
                .child({
                    let title_el = div()
                        .min_w_0()
                        .text_size(theme.font_sizes.fs_13)
                        .text_color(theme.fg_strong)
                        .child(highlighted_text(title.clone(), highlights, theme));
                    if entry.spoilered {
                        let seed = spoiler_seed(entry.meta.id.as_str());
                        let desired_w = spoiler_width_px(title.chars().count(), seed);
                        let is_row_hovered =
                            self.hovered_session_id.as_ref() == Some(&entry.meta.id);
                        Spoiler::new(
                            SharedString::from(format!(
                                "ss-row-spoiler-{}",
                                entry.meta.id.as_str()
                            )),
                            seed,
                            desired_w,
                            px(14.0),
                            theme.fg_strong,
                            title_el,
                        )
                        .fill_width(false)
                        .revealed(is_row_hovered)
                        .into_any_element()
                    } else {
                        title_el.into_any_element()
                    }
                })
                .when(entry.is_current, |this| {
                    this.child(Chip::new(t!("overlay-sessions-chip-current")).tone(ChipTone::Green))
                })
                .when(confirm_armed, |this| {
                    this.child(
                        Chip::new(t!("overlay-sessions-chip-confirm-delete")).tone(ChipTone::Red),
                    )
                })
                .into_any_element()
        };

        let id_for_rename = entry.meta.id.clone();
        let title_for_rename = title;
        let id_for_delete = entry.meta.id.clone();
        let is_current = entry.is_current;
        let id_for_hover = entry.meta.id.clone();
        let id_for_click = entry.meta.id.clone();

        div()
            .id(("ss-row", row_ix))
            .w_full()
            .min_h(px(44.0))
            .px(theme.spacing.s8)
            .py(theme.spacing.s4)
            .rounded(theme.radii.sm)
            .cursor_default()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s8)
            .when(selected, |this| this.bg(theme.sel))
            .when(!selected, |this| this.hover(|s| s.bg(theme.hover)))
            .on_hover(cx.listener(move |this, &is_hovered, _window, cx| {
                if is_hovered {
                    if this.hovered_session_id.as_ref() != Some(&id_for_hover) {
                        this.hovered_session_id = Some(id_for_hover.clone());
                        cx.notify();
                    }
                } else if this.hovered_session_id.as_ref() == Some(&id_for_hover) {
                    this.hovered_session_id = None;
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(move |this, _, _window, cx| {
                this.select_row_pos(pos, cx);
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.renaming_id.is_none() {
                    this.switch_to(id_for_click.clone(), window, cx);
                }
            }))
            .child(self.render_status_glyph(entry, theme))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(theme.spacing.s2)
                    .child(title_row)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .min_w_0()
                            .text_size(theme.font_sizes.fs_11)
                            .when_some(entry.status.row_prefix(), |this, prefix| {
                                let color = match entry.status {
                                    SessionStatus::WaitingForInput => theme.yellow,
                                    SessionStatus::Failed => theme.red,
                                    SessionStatus::Running | SessionStatus::Idle => theme.fg_dim,
                                };
                                this.child(div().flex_shrink_0().text_color(color).child(prefix))
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .text_color(theme.fg_faint)
                                    .truncate()
                                    .child(meta_line),
                            ),
                    ),
            )
            .when(selected && !is_renaming, |this| {
                this.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s2)
                        .flex_shrink_0()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            IconButton::new(
                                ("ss-ren", row_ix),
                                pencil_icon(theme.fg_dim, px(13.0)),
                            )
                            .small()
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.begin_rename(
                                        id_for_rename.clone(),
                                        &title_for_rename,
                                        window,
                                        cx,
                                    );
                                },
                            )),
                        )
                        .when(!is_current, |row_actions| {
                            row_actions.child(
                                IconButton::new(
                                    ("ss-del", row_ix),
                                    trash_icon(
                                        if confirm_armed {
                                            theme.red
                                        } else {
                                            theme.fg_dim
                                        },
                                        px(13.0),
                                    ),
                                )
                                .small()
                                .variant(if confirm_armed {
                                    ButtonVariant::Danger
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.request_delete(
                                            id_for_delete.clone(),
                                            is_current,
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            )
                        }),
                )
            })
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_faint)
                    .child(age),
            )
            .into_any_element()
    }
}

impl Render for SessionSwitcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity_id = cx.entity_id();
        let theme = cx.theme().clone();
        let viewport = crate::frame::size(window, cx);
        let wide = f32::from(viewport.width) >= 820.0;
        let (modal_w, modal_max_h, top_pad) = modal_dimensions(viewport, wide);

        let body = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .child(self.render_sessions_list(modal_max_h, &theme, cx))
            .when(wide, |this| {
                this.child(self.render_preview_pane(&theme, cx))
            });

        let modal = div()
            .id(("session-switcher-modal", entity_id))
            .key_context(SESSION_SWITCHER_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .w(modal_w)
            .max_h(modal_max_h)
            .bg(theme.raised)
            .border(theme.borders.thin)
            .border_color(theme.line_strong)
            .rounded(theme.radii.lg)
            .shadow(vec![theme.shadow_modal.clone()])
            .overflow_hidden()
            .child(self.render_sessions_header(&theme, cx))
            .child(body)
            .child(render_sessions_footer(&theme));

        let animate_spoilers =
            window.is_window_active() && self.entries.iter().any(|e| e.spoilered);
        let scrim = div()
            .id(("session-switcher-scrim", entity_id))
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .pt(top_pad)
            .bg(theme.scrim)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close(window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(modal)
            .when(animate_spoilers, |this| {
                this.child(spoiler_frame_driver(("ss-spoiler-driver", entity_id)))
            });

        deferred(scrim).with_priority(10)
    }
}
