//! GUI-only Simple / Advanced switch of the model picker, in Settings › Appearance.

use gpui::prelude::*;
use gpui::{AnyElement, Context, div};

use pled_harness_i18n::t;

use crate::overlays::models::ModelPickerView;
use crate::theme::Theme;
use crate::widgets::{SegmentedControl, SegmentedOption};

use super::settings::SettingsView;
use super::settings_dynamic::{DynamicRowTarget, SettingsFocusTarget, decorate_focus_target};
use super::settings_logic::SettingsAction;
use super::settings_sections::section_heading;

pub(super) fn render_picker_view_section(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let options = ModelPickerView::ALL
        .iter()
        .copied()
        .map(|v| {
            SegmentedOption::new(
                v,
                match v {
                    ModelPickerView::Simple => t!("settings-appearance-picker-simple"),
                    ModelPickerView::Advanced => t!("settings-appearance-picker-advanced"),
                },
            )
        })
        .collect();
    let control = SegmentedControl::new(
        "settings-picker-view",
        options,
        view.input.model_picker_view,
    )
    .on_change(cx.listener(|this, next: &ModelPickerView, _window, cx| {
        this.input.model_picker_view = *next;
        this.emit_action(SettingsAction::SetModelPickerView(*next), cx);
        cx.notify();
    }));
    let row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_x(theme.spacing.s24)
        .gap_y(theme.spacing.s8)
        .py(theme.spacing.s12)
        .border_b(theme.borders.thin)
        .border_color(theme.line)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(gpui::px(220.0))
                .gap(theme.spacing.s2)
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_13)
                        .text_color(theme.fg_strong)
                        .child(t!("settings-appearance-picker-title")),
                )
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(t!("settings-appearance-picker-desc")),
                )
                .child(
                    div()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child("gui.model_picker_view"),
                ),
        )
        .child(div().flex_shrink_0().child(control))
        .into_any_element();

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s4)
        .pt(theme.spacing.s16)
        .child(section_heading(
            &t!("settings-appearance-picker-heading"),
            theme,
        ))
        .child(decorate_focus_target(
            row,
            SettingsFocusTarget::Dynamic(DynamicRowTarget::ModelPickerView),
            view,
            theme,
            cx,
        ))
        .into_any_element()
}
