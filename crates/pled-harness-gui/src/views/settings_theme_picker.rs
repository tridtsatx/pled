//! Theme picker of Settings › Appearance: builtin and file themes with hover preview, and the
//! folder / export / import buttons.
//!
//! The list is read (`[meta]` only) when the page opens or the themes directory changes and is
//! dropped when the page closes; nothing about it is cached beyond that.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, px};
use pled_harness_config::registry::SettingsTab;
use pled_harness_config::toml;
use pled_harness_i18n::t;

use crate::icons::check_icon;
use crate::theme::{Theme, ThemeDir, ThemeListing, ThemeMode};
use crate::widgets::{Button, Chip, ChipTone};

use super::settings::SettingsView;
use super::settings_logic::{SettingsAction, ThemeAction};
use super::settings_sections::section_heading;

/// Longest the list grows before it scrolls.
const LIST_MAX_HEIGHT: f32 = 264.0;

/// How long the pointer rests on a row before its theme is previewed: sweeping across the list
/// (a light theme among dark ones) must not flash the whole window.
const PREVIEW_DWELL: Duration = Duration::from_millis(250);

impl SettingsView {
    /// Re-reads the themes directory for the picker.
    pub fn refresh_themes(&mut self, cx: &mut Context<Self>) {
        self.themes = ThemeDir::for_paths(&self.input.paths).list();
        cx.notify();
    }

    /// Bookkeeping when the active tab changes: the list is read on entering Appearance and freed
    /// on leaving it, and the shell is told so the directory watcher follows the page.
    pub(super) fn track_theme_page(&mut self, previous: SettingsTab, cx: &mut Context<Self>) {
        let was = previous == SettingsTab::Appearance;
        let is = self.active_tab == SettingsTab::Appearance;
        if was == is {
            return;
        }
        if is {
            self.themes = ThemeDir::for_paths(&self.input.paths).list();
        } else {
            self.themes = Vec::new();
            self.theme_dwell = None;
        }
        self.emit_action(SettingsAction::Theme(ThemeAction::PageChanged), cx);
    }

    /// Arms the one-shot timer that previews `id` once the pointer has rested on its row; a
    /// timer armed before is cancelled. Nothing ticks otherwise.
    fn arm_preview_dwell(&mut self, id: String, cx: &mut Context<Self>) {
        self.theme_dwell = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PREVIEW_DWELL).await;
            let _ = this.update(cx, |this, cx| {
                this.emit_action(SettingsAction::Theme(ThemeAction::Preview(Some(id))), cx);
            });
        }));
    }
}

pub(super) fn render_theme_picker(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let active = theme.id.as_ref();
    let rows: Vec<AnyElement> = view
        .themes
        .iter()
        .enumerate()
        .map(|(index, listing)| render_theme_item(index, listing, listing.id == active, theme, cx))
        .collect();
    let folder = pled_harness_config::theme_dir(&view.input.paths);

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .pt(theme.spacing.s12)
        .child(section_heading(
            &t!("settings-appearance-themes-heading"),
            theme,
        ))
        .child(
            div()
                .id("settings-theme-list-frame")
                .relative()
                .w_full()
                .rounded(theme.components.input.radius)
                .border(theme.components.input.border_width)
                .border_color(theme.line)
                .bg(theme.components.input.bg)
                .overflow_hidden()
                .on_hover(cx.listener(|this, hovered: &bool, _window, cx| {
                    if !*hovered {
                        this.theme_dwell = None;
                        this.emit_action(SettingsAction::Theme(ThemeAction::Preview(None)), cx);
                    }
                }))
                .child(
                    div()
                        .id("settings-theme-list")
                        .w_full()
                        .max_h(px(LIST_MAX_HEIGHT))
                        .overflow_y_scroll()
                        .track_scroll(&view.theme_scroll)
                        .on_scroll(crate::widgets::scrollbar::contain_scroll(
                            view.theme_scroll.clone(),
                        ))
                        .child(
                            div()
                                .w_full()
                                .p(theme.components.popover.padding)
                                .flex()
                                .flex_col()
                                .children(rows),
                        ),
                )
                .child(crate::widgets::Scrollbar::vertical(
                    "settings-theme-scrollbar",
                    view.theme_scroll.clone(),
                )),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(theme.spacing.s6)
                .child(
                    Button::new(
                        "settings-theme-open-folder",
                        t!("settings-appearance-themes-open-folder"),
                    )
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.emit_action(SettingsAction::Theme(ThemeAction::OpenFolder), cx);
                    })),
                )
                .child(
                    Button::new(
                        "settings-theme-export",
                        t!("settings-appearance-themes-export"),
                    )
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.emit_action(SettingsAction::Theme(ThemeAction::Export), cx);
                    })),
                )
                .child(
                    Button::new(
                        "settings-theme-import-zed",
                        t!("settings-appearance-themes-import-zed"),
                    )
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.emit_action(SettingsAction::Theme(ThemeAction::ImportZed), cx);
                    })),
                ),
        )
        .child(
            div()
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_faint)
                .child(t!(
                    "settings-appearance-themes-note",
                    folder = folder.display().to_string()
                )),
        )
        .into_any_element()
}

fn render_theme_item(
    index: usize,
    listing: &ThemeListing,
    is_active: bool,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let menu = &theme.components.menu;
    let usable = listing.error.is_none();
    let id = listing.id.clone();
    let preview_id = listing.id.clone();
    let kind = if listing.builtin {
        t!("settings-appearance-themes-kind-builtin")
    } else {
        t!("settings-appearance-themes-kind-file")
    };
    let appearance = listing.appearance.map(|mode| match mode {
        ThemeMode::Dark => t!("settings-appearance-themes-mode-dark"),
        ThemeMode::Light => t!("settings-appearance-themes-mode-light"),
    });

    let mut row = div()
        .id(("settings-theme-item", index))
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s8)
        .h(menu.height)
        .flex_shrink_0()
        .px(menu.pad_x)
        .rounded(menu.radius)
        .text_size(theme.font_sizes.fs_13)
        .text_color(if usable { theme.fg } else { theme.fg_faint })
        .when(is_active, |row| {
            row.bg(theme.sel).text_color(theme.fg_strong)
        })
        .child(
            div()
                .w(px(14.0))
                .flex_shrink_0()
                .children(is_active.then(|| check_icon(theme.accent_text, px(13.0)))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(if is_active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .child(SharedString::from(listing.label.clone())),
        );

    if let Some(error) = &listing.error {
        row = row
            .child(
                div()
                    .max_w(px(320.0))
                    .min_w_0()
                    .truncate()
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.red)
                    .child(SharedString::from(error.clone())),
            )
            .cursor_default();
    } else {
        row = row
            .cursor_pointer()
            .when(!is_active, |row| row.hover(|style| style.bg(theme.hover)))
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                // A row left for another keeps showing its preview until the next one's dwell
                // (or the list is left); only the pending timer goes.
                if *hovered {
                    this.arm_preview_dwell(preview_id.clone(), cx);
                } else {
                    this.theme_dwell = None;
                }
            }))
            .on_click(cx.listener(move |this, _, _window, cx| {
                this.theme_dwell = None;
                this.commit_value("gui.theme", toml::Value::String(id.clone()), cx);
            }));
    }

    row.children(appearance.map(|text| Chip::new(text).mono(true)))
        .child(Chip::new(kind).tone(if listing.builtin {
            ChipTone::Neutral
        } else {
            ChipTone::Accent
        }))
        .into_any_element()
}
