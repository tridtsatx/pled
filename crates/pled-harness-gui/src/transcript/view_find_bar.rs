//! The find bar floating over the transcript's top-right corner (`Ctrl+F`).

use gpui::prelude::*;
use gpui::{AnyElement, Context, div, px};
use pled_harness_i18n::t;

use crate::icons::{arrow_down_icon, arrow_up_icon, x_icon};
use crate::theme::ActiveTheme as _;
use crate::widgets::IconButton;

use super::navigate::FindState;
use super::view::{TranscriptView, TranscriptViewEvent};

impl TranscriptView {
    pub(super) fn render_find_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let FindState { needle, .. } = self.find.as_ref()?;
        let counter = self.find_counter();
        let none = !needle.is_empty() && counter.starts_with("0/");
        let theme = cx.theme();
        Some(
            div()
                .absolute()
                .top(theme.spacing.s8)
                .left_0()
                .right_0()
                .px(theme.spacing.s12)
                .flex()
                .flex_row()
                .justify_end()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .max_w_full()
                        .min_w_0()
                        .gap(theme.spacing.s6)
                        .p(theme.spacing.s6)
                        .bg(theme.raised)
                        .border(theme.borders.thin)
                        .border_color(theme.line_strong)
                        .rounded(theme.radii.md)
                        .shadow(vec![theme.shadow_pop.clone()])
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(110.0))
                                .w(px(220.0))
                                .max_w(px(220.0))
                                .child(self.find_input.clone()),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .min_w(px(32.0))
                                .text_size(theme.font_sizes.fs_12)
                                .text_color(if none { theme.red } else { theme.fg_dim })
                                .whitespace_nowrap()
                                .child(if none {
                                    t!("transcript-find-no-match")
                                } else {
                                    counter
                                }),
                        )
                        .child(
                            IconButton::new("find-prev", arrow_up_icon(theme.fg_dim, px(13.0)))
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| this.find_step(-1, cx))),
                        )
                        .child(
                            IconButton::new("find-next", arrow_down_icon(theme.fg_dim, px(13.0)))
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| this.find_step(1, cx))),
                        )
                        .child(
                            IconButton::new("find-close", x_icon(theme.fg_dim, px(13.0)))
                                .small()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_find(window, cx);
                                    cx.emit(TranscriptViewEvent::FindClosed);
                                })),
                        ),
                )
                .into_any_element(),
        )
    }
}
