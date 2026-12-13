//! The Fusion row of [`ModelPicker`]: instead of applying a model it reveals the
//! Lead and Sidekick selectors and confirms them as one `SetFusion` request.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, MouseButton, SharedString, Window, div, px};
use pled_harness_app::state::FusionHalf;
use pled_harness_i18n::t;
use pled_harness_types::{ModelRoute, is_fusion_route};

use crate::icons::{arrow_left_icon, arrow_right_icon};
use crate::theme::Theme;
use crate::widgets::Button;

use super::format::pretty_model_name;
use super::picker::ModelPicker;
use super::types::ModelPickerEvent;

impl ModelPicker {
    /// The highlighted row is the Fusion entry.
    pub(super) fn fusion_row_selected(&self) -> bool {
        self.selected_route.as_ref().is_some_and(is_fusion_route)
    }

    /// Re-derives the selectors from the catalog after it changed.
    pub(super) fn refresh_fusion(&mut self) {
        self.fusion
            .refresh(&self.input.models, self.input.current_fusion.as_ref());
    }

    /// Left / right on the Fusion row: the focused selector's model.
    pub(super) fn step_fusion(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.fusion.step_focused(forward);
        cx.notify();
    }

    /// Tab on the Fusion row: the other selector.
    pub(super) fn toggle_fusion_focus(&mut self, cx: &mut Context<Self>) {
        self.fusion.toggle_focus();
        cx.notify();
    }

    fn click_fusion_arrow(&mut self, half: FusionHalf, forward: bool, cx: &mut Context<Self>) {
        self.fusion.set_focus(half);
        self.fusion.step(half, forward);
        cx.notify();
    }

    /// Enter on the Fusion row: ask for the selected pair. Returns whether the
    /// highlighted row was the Fusion entry (handled, whatever the outcome).
    pub(super) fn apply_fusion(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.fusion_row_selected() {
            return false;
        }
        if let Some(choice) = self.fusion.choice() {
            cx.emit(ModelPickerEvent::ApplyFusion(choice));
        }
        true
    }

    /// "Turn off Fusion": only while the session runs in Fusion, whatever the
    /// highlighted row (the button lives on the Fusion row's panel).
    pub(super) fn turn_off_fusion(&mut self, cx: &mut Context<Self>) {
        if self.input.current_fusion.is_some() {
            cx.emit(ModelPickerEvent::TurnOffFusion);
        }
    }

    /// A selector's model as the picker names models elsewhere.
    fn fusion_pick_name(&self, route: Option<&ModelRoute>) -> SharedString {
        route
            .and_then(|route| self.input.models.iter().find(|model| &model.route == route))
            .map_or_else(
                || t!("app-fusion-no-model").into(),
                |model| pretty_model_name(model).into(),
            )
    }

    /// The Lead / Sidekick panel shown while the Fusion row is highlighted;
    /// `None` on every other row, so nothing is built for them.
    pub(super) fn render_fusion_panel(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.fusion_row_selected() {
            return None;
        }
        let ready = self.fusion.choice().is_some();
        Some(
            div()
                .id("msx-fusion-panel")
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(theme.spacing.s8)
                .p(theme.spacing.s12)
                .rounded(theme.radii.md)
                .border(theme.borders.thin)
                .border_color(theme.accent_line)
                .bg(theme.surface)
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(t!("overlay-models-fusion-intro")),
                )
                .child(self.render_fusion_half(FusionHalf::Lead, theme, cx))
                .child(self.render_fusion_half(FusionHalf::Sidekick, theme, cx))
                .child(
                    Button::new(
                        "msx-fusion-apply",
                        if self.input.current_fusion.is_some() {
                            t!("overlay-models-fusion-apply")
                        } else {
                            t!("overlay-models-fusion-use")
                        },
                    )
                    .primary()
                    .full_width(true)
                    .kbd("Enter")
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.apply_fusion(window, cx);
                    })),
                )
                .when(self.input.current_fusion.is_some(), |this| {
                    this.child(
                        Button::new("msx-fusion-off", t!("overlay-models-fusion-turn-off"))
                            .full_width(true)
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.turn_off_fusion(cx);
                            })),
                    )
                })
                .into_any_element(),
        )
    }

    fn render_fusion_half(
        &self,
        half: FusionHalf,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focused = self.fusion.focus() == half;
        let steppable = self.fusion.steppable();
        let name = self.fusion_pick_name(self.fusion.pick(half));
        let arrow = |forward: bool, cx: &mut Context<Self>| -> AnyElement {
            let color = theme.fg_dim;
            div()
                .id((
                    if forward {
                        "msx-fusion-next"
                    } else {
                        "msx-fusion-prev"
                    },
                    half as usize,
                ))
                .cursor_pointer()
                .flex_shrink_0()
                .p(theme.spacing.s2)
                .rounded(theme.radii.xs)
                .hover(|s| s.bg(theme.hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _window, cx| {
                    cx.stop_propagation();
                    this.click_fusion_arrow(half, forward, cx);
                }))
                .child(if forward {
                    arrow_right_icon(color, px(12.0)).into_any_element()
                } else {
                    arrow_left_icon(color, px(12.0)).into_any_element()
                })
                .into_any_element()
        };
        // Two lines, so a narrow panel (the Advanced detail pane) and long model
        // names both fit: the half's label and hint over `‹ name ›`.
        div()
            .id(("msx-fusion-half", half as usize))
            .cursor_pointer()
            .flex()
            .flex_col()
            .gap(theme.spacing.s4)
            .px(theme.spacing.s8)
            .py(theme.spacing.s6)
            .rounded(theme.radii.sm)
            .border(theme.borders.thin)
            .border_color(if focused {
                theme.accent_line
            } else {
                theme.line
            })
            .bg(if focused { theme.sel } else { theme.bg_side })
            .on_click(cx.listener(move |this, _, _window, cx| {
                this.fusion.set_focus(half);
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .gap(theme.spacing.s8)
                    .child(
                        div()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .text_size(theme.font_sizes.fs_13)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.fg_strong)
                            .child(half.label()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(half.hint()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .when(steppable, |this| this.child(arrow(false, cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .justify_center()
                            .text_size(theme.font_sizes.fs_13)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.accent_text)
                            .child(div().min_w_0().truncate().child(name)),
                    )
                    .when(steppable, |this| this.child(arrow(true, cx))),
            )
            .into_any_element()
    }
}
