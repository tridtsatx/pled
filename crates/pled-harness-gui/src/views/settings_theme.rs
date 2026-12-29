//! GUI-only Dark/Light segmented theme switch section for [`super::SettingsView`].

use gpui::prelude::*;
use gpui::{AnyElement, Context, div, px};
use pled_harness_app::settings_catalog;
use pled_harness_config::registry::SettingsTab;
use pled_harness_config::toml;
use pled_harness_i18n::t;

use crate::theme::{Theme, ThemeMode};
use crate::widgets::{Button, SegmentedControl, SegmentedOption};

use super::settings::SettingsView;
use super::settings_dynamic::{DynamicRowTarget, SettingsFocusTarget, decorate_focus_target};
use super::settings_logic::{DARK_THEME_NAME, theme_name_for_mode};
use super::settings_row::highlighted_text;
use super::settings_search::RankedSettingHit;
use super::settings_sections::section_heading;
use super::settings_theme_picker::render_theme_picker;

pub(super) fn render_theme_section(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s4)
        .child(section_heading(
            &t!("settings-appearance-theme-heading"),
            theme,
        ))
        .child(render_theme_row(view, false, None, theme, cx))
        .child(render_theme_picker(view, theme, cx))
        .into_any_element()
}

pub(super) fn render_theme_row(
    view: &SettingsView,
    show_tab: bool,
    hit: Option<&RankedSettingHit>,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    // The active theme's own appearance (a file theme can be light whatever its name says).
    let mode = theme.mode;
    let modified = view.config.gui.theme_name() != DARK_THEME_NAME;
    let title = t!("settings-appearance-theme-title");
    let label_el = match hit {
        Some(h) if !h.label_highlights.is_empty() => {
            highlighted_text(&title, &h.label_highlights, theme)
        }
        _ => div().child(title).into_any_element(),
    };
    let key_el = match hit {
        Some(h) if !h.key_highlights.is_empty() => {
            highlighted_text("gui.theme", &h.key_highlights, theme)
        }
        _ => div().child("gui.theme").into_any_element(),
    };
    let prefix = show_tab.then(|| {
        div()
            .id("settings-hit-jump-theme")
            .cursor_pointer()
            .hover(|s| s.text_color(theme.accent_text))
            .on_click(cx.listener(|this, _, window, cx| {
                this.jump_to_target(
                    SettingsTab::Appearance,
                    SettingsFocusTarget::Dynamic(DynamicRowTarget::Theme),
                    window,
                    cx,
                );
            }))
            .child(format!(
                "{} · {} · ",
                settings_catalog::tab_label(SettingsTab::Appearance),
                settings_catalog::group_name("Theme")
            ))
    });
    let control = SegmentedControl::new(
        "settings-theme-mode",
        vec![
            SegmentedOption::new(ThemeMode::Dark, t!("settings-appearance-theme-dark")),
            SegmentedOption::new(ThemeMode::Light, t!("settings-appearance-theme-light")),
        ],
        mode,
    )
    .on_change(cx.listener(|this, next: &ThemeMode, _window, cx| {
        let name = theme_name_for_mode(*next).to_owned();
        this.commit_value("gui.theme", toml::Value::String(name), cx);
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
                .min_w(px(220.0))
                .gap(theme.spacing.s2)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s6)
                        .text_size(theme.font_sizes.fs_13)
                        .text_color(theme.fg_strong)
                        .child(label_el)
                        .when(modified, |d| {
                            d.child(div().size(px(6.0)).rounded_full().bg(theme.yellow))
                        }),
                )
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(t!("settings-appearance-theme-desc")),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .flex_wrap()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .children(prefix)
                        .child(key_el)
                        .when(modified, |d| {
                            d.child(format!(
                                " · {}",
                                t!("settings-row-default", value = DARK_THEME_NAME)
                            ))
                        }),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .gap(theme.spacing.s6)
                .child(control)
                .when(modified, |d| {
                    d.child(
                        Button::new("settings-reset-theme", t!("common-reset"))
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.reset_setting("gui.theme", window, cx);
                            })),
                    )
                }),
        )
        .into_any_element();

    if show_tab {
        row
    } else {
        decorate_focus_target(
            row,
            SettingsFocusTarget::Dynamic(DynamicRowTarget::Theme),
            view,
            theme,
            cx,
        )
    }
}
