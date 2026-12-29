//! Layout render helpers for [`super::SettingsView`]: header bar, left tab navigation,
//! main scroll pane, search results list, and tab group assembly.

use gpui::prelude::*;
use gpui::{
    AnyElement, Bounds, Context, FontWeight, KeyDownEvent, Modifiers, Pixels, Window, div, point,
    px, transparent_black,
};
use pled_harness_app::settings_catalog::{self, Row, tab_rows};
use pled_harness_config::registry::SettingsTab;
use pled_harness_i18n::t;

use crate::icons::{
    arrow_down_icon, arrow_left_icon, brain_icon, cloud_icon, cpu_icon, file_text_icon, globe_icon,
    keyboard_icon, layers_icon, lock_icon, palette_icon, phone_icon, plug_icon, search_icon,
    server_icon, terminal_icon, tool_icon,
};
use crate::prompts::INLINE_INPUT_KEY_CONTEXT;
use crate::remote::gate;
use crate::theme::Theme;
use crate::widgets::text_input::DEFAULT_TEXT_INPUT_KEY_CONTEXT;
use crate::widgets::{Button, Chip, IconButton, Scrollbar};

use super::beginner_gate;
use super::settings::SettingsView;
use super::settings_cli::render_cli_section;
use super::settings_disk::render_disk_section;
use super::settings_dynamic::{
    DynamicRowTarget, SearchableRow, SettingsFocusTarget, render_dynamic_search_hit,
};
use super::settings_logic::SettingsAction;
use super::settings_network::{render_network_lists, render_network_status};
use super::settings_picker_view::render_picker_view_section;
use super::settings_privacy::render_privacy_section;
use super::settings_profiles_view::render_profiles_section;
use super::settings_providers::render_providers_section;
use super::settings_remote::render_remote_section;
use super::settings_row::{SettingRowOpts, render_setting_row};
use super::settings_search::RankedSettingsSearch;
use super::settings_sections::{
    RulesDraftOp, render_mcp_section, render_rules_section_interactive,
};
use super::settings_sections_extra::{render_daemon_section, render_keys_section};
use super::settings_theme::{render_theme_row, render_theme_section};
use super::settings_update::render_update_section;

impl SettingsView {
    /// Jumps from a search hit to its owning `tab`, clears search, highlights `target`, and
    /// schedules scrolling `main_scroll` to bring `target` into view on the next paint.
    pub fn jump_to_target(
        &mut self,
        tab: SettingsTab,
        target: SettingsFocusTarget,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let previous_tab = self.active_tab;
        self.active_tab = tab;
        self.memory_nav_active = false;
        self.track_theme_page(previous_tab, cx);
        if tab == SettingsTab::Network {
            self.request_network_status_once(cx);
        }
        if tab == SettingsTab::Remote {
            self.request_remote_status_once(cx);
        }
        if tab == SettingsTab::Updates {
            self.request_update_status_once(cx);
        }
        if tab == SettingsTab::Privacy {
            self.request_telemetry_status_once(cx);
        }
        if tab == SettingsTab::Disk {
            self.request_disk_once(cx);
        }
        if tab == SettingsTab::Shell {
            self.request_cli_status_once(cx);
        }
        self.open_select_key = None;
        self.query.clear();
        self.search_results = RankedSettingsSearch::default();
        self.search_input
            .update(cx, |input, cx| input.clear(window, cx));
        self.highlighted_target = Some(target.clone());
        self.pending_scroll_target = Some(target);
        self.main_scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    pub(super) fn is_target_highlighted(&self, target: &SettingsFocusTarget) -> bool {
        self.highlighted_target.as_ref() == Some(target)
    }

    pub(super) fn is_target_pending_scroll(&self, target: &SettingsFocusTarget) -> bool {
        self.pending_scroll_target.as_ref() == Some(target)
    }

    pub(super) fn scroll_to_target_bounds(
        &mut self,
        target: &SettingsFocusTarget,
        row_bounds: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.pending_scroll_target.as_ref() != Some(target) {
            return;
        }
        self.pending_scroll_target = None;
        let viewport = self.main_scroll.bounds();
        let vp_top = f32::from(viewport.top());
        let vp_bottom = f32::from(viewport.bottom());
        let row_top = f32::from(row_bounds.top());
        let row_bottom = f32::from(row_bounds.bottom());
        if vp_bottom <= vp_top || (row_top >= vp_top + 16.0 && row_bottom <= vp_bottom - 16.0) {
            return;
        }
        let current = self.main_scroll.offset();
        let max_y = f32::from(self.main_scroll.max_offset().y).max(0.0);
        let delta_y = (vp_top + 24.0) - row_top;
        let next_y = (f32::from(current.y) + delta_y).clamp(-max_y, 0.0);
        self.main_scroll.set_offset(point(current.x, px(next_y)));
        cx.notify();
    }

    pub(super) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let key = ks.key.as_str();
        let mods = &ks.modifiers;

        if key == "escape" && !mods.modified() {
            self.handle_escape(window, cx);
            cx.stop_propagation();
        } else if is_focus_search_shortcut(key, mods, is_text_input_focused(window)) {
            self.focus_search(window, cx);
            cx.stop_propagation();
        }
    }
}

/// A text input (inline prompt input or `TextInput`) holds the keyboard focus.
fn is_text_input_focused(window: &Window) -> bool {
    window.context_stack().iter().any(|ctx| {
        ctx.contains(INLINE_INPUT_KEY_CONTEXT) || ctx.contains(DEFAULT_TEXT_INPUT_KEY_CONTEXT)
    })
}

/// Ctrl/Cmd+F always jumps to the search box; a bare `/` does only when it is not
/// a character being typed into a focused text input.
fn is_focus_search_shortcut(key: &str, mods: &Modifiers, text_input_focused: bool) -> bool {
    (key == "f" && (mods.control || mods.platform) && !mods.alt)
        || (key == "/" && !mods.modified() && !text_input_focused)
}

pub(super) fn render_header(
    view: &SettingsView,
    narrow: bool,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let entity_id = cx.entity_id();
    let has_query = !view.query.is_empty();
    let beginner = view.config.ui.beginner_mode;

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(if narrow {
            theme.spacing.s8
        } else {
            theme.spacing.s12
        })
        .h(px(44.0))
        .pl(theme.spacing.s8)
        .pr(theme.spacing.s12)
        .border_b(theme.borders.thin)
        .border_color(theme.line)
        .overflow_hidden()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(if narrow {
                    theme.spacing.s6
                } else {
                    theme.spacing.s12
                })
                .when(!narrow, |d| d.flex_1().min_w_0())
                .when(narrow, |d| d.flex_shrink_0())
                .child(
                    IconButton::new(
                        ("settings-back", entity_id),
                        arrow_left_icon(theme.fg_dim, px(16.0)),
                    )
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.emit_action(SettingsAction::Close, cx);
                    })),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(theme.font_sizes.fs_14)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_strong)
                        .child(t!("settings-title")),
                )
                .when(!beginner && !narrow, |this| {
                    this.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.fg_dim)
                            .truncate()
                            .child(view.input.config_path_display.clone()),
                    )
                })
                .when(beginner, |this| {
                    this.when(!narrow, |d| d.child(div().flex_1())).child(
                        Button::new(
                            ("settings-exit-beginner", entity_id),
                            t!("settings-beginner-exit-button"),
                        )
                        .small()
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.commit_value(
                                "ui.beginner_mode",
                                pled_harness_config::toml::Value::Boolean(false),
                                cx,
                            );
                        })),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .when(narrow, |d| d.flex_1().min_w_0())
                .when(!narrow, |d| d.flex_shrink_0())
                .gap(theme.spacing.s6)
                .child(
                    div()
                        .flex_shrink_0()
                        .child(search_icon(theme.fg_faint, px(14.0))),
                )
                .child(
                    div()
                        .when(narrow, |d| d.flex_1().min_w_0())
                        .when(!narrow, |d| d.w(px(236.0)))
                        .child(view.search_input.clone()),
                )
                .when(!narrow || has_query, |this| {
                    this.child(
                        div()
                            .when(!narrow, |d| d.min_w(px(52.0)))
                            .flex_shrink_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_end()
                            .when(has_query, |this| {
                                this.child(
                                    Button::new(
                                        ("settings-clear-search", entity_id),
                                        t!("settings-search-clear"),
                                    )
                                    .ghost()
                                    .small()
                                    .on_click(cx.listener(
                                        |this, _, window, cx| {
                                            this.clear_search(window, cx);
                                        },
                                    )),
                                )
                            }),
                    )
                }),
        )
        .into_any_element()
}

pub(super) fn render_nav(
    view: &SettingsView,
    nav_width: gpui::Pixels,
    narrow: bool,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let entity_id = cx.entity_id();
    let searching = view.is_searching();

    let remote = view.input.remote_host.is_some();
    let beginner = view.config.ui.beginner_mode;
    let shown_tabs = SettingsTab::ALL.into_iter().filter(move |tab| {
        gate::settings_tab_shown(*tab, remote) && beginner_gate::settings_tab_shown(*tab, beginner)
    });
    let tab_buttons = shown_tabs.map(|tab| {
        let active = !searching && !view.memory_nav_active && view.active_tab == tab;
        let hit_count = view.search_results.tab_counts[tab.index()];
        let muted = searching && hit_count == 0;

        let fg = if active {
            theme.fg_strong
        } else if muted {
            theme.fg_faint
        } else {
            theme.fg_dim
        };

        div()
            .id(("settings-nav-tab", tab.index()))
            .cursor_pointer()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s8)
            .h(px(30.0))
            .flex_shrink_0()
            .px(theme.spacing.s8)
            .rounded(theme.radii.sm)
            .bg(if active {
                theme.sel
            } else {
                transparent_black()
            })
            .text_size(theme.font_sizes.fs_13)
            .text_color(fg)
            .when(active, |this| this.font_weight(FontWeight::SEMIBOLD))
            .when(!active, |this| {
                this.hover(|s| s.bg(theme.hover).text_color(theme.fg))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_tab(tab, window, cx);
            }))
            .child(tab_icon(tab, fg, px(15.0)))
            .child(
                div()
                    .when(!narrow, |d| d.flex_1().min_w_0().truncate())
                    .child(settings_catalog::tab_label(tab)),
            )
            .when(searching && hit_count > 0, |this| {
                this.child(Chip::new(format!("{hit_count}")).mono(true))
            })
    });

    let memory_active = !searching && view.memory_nav_active;
    let memory_fg = if memory_active {
        theme.fg_strong
    } else if searching {
        theme.fg_faint
    } else {
        theme.fg_dim
    };
    let memory_nav_button = (!beginner).then(|| {
        div()
            .id("settings-nav-memory")
            .cursor_pointer()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s8)
            .h(px(30.0))
            .flex_shrink_0()
            .px(theme.spacing.s8)
            .rounded(theme.radii.sm)
            .bg(if memory_active {
                theme.sel
            } else {
                transparent_black()
            })
            .text_size(theme.font_sizes.fs_13)
            .text_color(memory_fg)
            .when(memory_active, |this| this.font_weight(FontWeight::SEMIBOLD))
            .when(!memory_active, |this| {
                this.hover(|s| s.bg(theme.hover).text_color(theme.fg))
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_memory_section(window, cx);
            }))
            .child(brain_icon(memory_fg, px(15.0)))
            .child(
                div()
                    .when(!narrow, |d| d.flex_1().min_w_0().truncate())
                    .child(t!("settings-nav-memory")),
            )
    });

    if narrow {
        return div()
            .id(("settings-nav-scroll", entity_id))
            .w_full()
            .flex_shrink_0()
            .bg(theme.bg_side)
            .border_b(theme.borders.thin)
            .border_color(theme.line)
            .overflow_x_scroll()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(2.0))
                    .px(theme.spacing.s8)
                    .py(theme.spacing.s6)
                    .children(tab_buttons)
                    .children(memory_nav_button),
            )
            .into_any_element();
    }

    div()
        .relative()
        .w(nav_width)
        .flex_shrink_0()
        .min_h(px(0.0))
        .bg(theme.bg_side)
        .border_r(theme.borders.thin)
        .border_color(theme.line)
        .child(
            div()
                .id(("settings-nav-scroll", entity_id))
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&view.nav_scroll)
                .child(
                    div()
                        .w_full()
                        .px(theme.spacing.s8)
                        .py(theme.spacing.s12)
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .children(tab_buttons)
                        .children(memory_nav_button),
                ),
        )
        .child(Scrollbar::vertical(
            ("settings-nav-scrollbar", entity_id),
            view.nav_scroll.clone(),
        ))
        .into_any_element()
}

pub(super) fn render_main_pane(
    view: &mut SettingsView,
    grid_cols: u16,
    narrow: bool,
    window: &mut Window,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let entity_id = cx.entity_id();
    let title = if view.is_searching() {
        t!("settings-search-results", query = view.query.trim())
    } else if view.memory_nav_active {
        t!("settings-nav-memory")
    } else {
        settings_catalog::tab_label(view.active_tab)
    };

    let content: AnyElement = if view.is_searching() {
        render_search_results(view, window, theme, cx)
    } else if view.memory_nav_active {
        view.memory_view.clone().into_any_element()
    } else {
        render_active_tab_content(view, grid_cols, window, theme, cx)
    };

    div()
        .relative()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .child(
            div()
                .id(("settings-main-scroll", entity_id))
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&view.main_scroll)
                .px(if narrow {
                    theme.spacing.s16
                } else {
                    theme.spacing.s32
                })
                .pt(theme.spacing.s20)
                .pb(theme.spacing.s48)
                .child(
                    div()
                        .w_full()
                        .max_w(px(860.0))
                        .flex()
                        .flex_col()
                        .gap(theme.spacing.s20)
                        .child(
                            div()
                                .text_size(theme.font_sizes.fs_16)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.fg_strong)
                                .child(title),
                        )
                        .child(content),
                ),
        )
        .child(Scrollbar::vertical(
            ("settings-main-scrollbar", entity_id),
            view.main_scroll.clone(),
        ))
        .into_any_element()
}

fn render_search_results(
    view: &mut SettingsView,
    window: &mut Window,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let hits = view.search_results.hits.clone();
    if hits.is_empty() {
        return div()
            .flex()
            .flex_col()
            .items_start()
            .gap(theme.spacing.s12)
            .child(
                div()
                    .text_size(theme.font_sizes.fs_13)
                    .text_color(theme.fg_dim)
                    .child(super::settings_row::render_inline_code_text(
                        &t!("settings-search-none"),
                        theme,
                    )),
            )
            .child(
                Button::new("settings-empty-clear", t!("settings-search-clear-all"))
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.clear_search(window, cx);
                    })),
            )
            .into_any_element();
    }

    let beginner = view.config.ui.beginner_mode;
    let rows: Vec<AnyElement> = hits
        .iter()
        .enumerate()
        .map(|(ix, hit)| match &hit.item {
            SearchableRow::Static(row) => render_setting_row(
                view,
                *row,
                SettingRowOpts {
                    show_tab: true,
                    hide_key: beginner,
                    hit: Some(hit),
                },
                window,
                theme,
                cx,
            ),
            SearchableRow::Dynamic(dyn_row) if dyn_row.target == DynamicRowTarget::Theme => {
                render_theme_row(view, true, Some(hit), theme, cx)
            }
            SearchableRow::Dynamic(dyn_row) => {
                render_dynamic_search_hit(ix, dyn_row, hit, theme, cx)
            }
        })
        .collect();

    div().flex().flex_col().children(rows).into_any_element()
}

fn render_active_tab_content(
    view: &mut SettingsView,
    grid_cols: u16,
    window: &mut Window,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let tab = view.active_tab;
    let remote_host = view.input.remote_host.clone();
    let beginner = view.config.ui.beginner_mode;
    let tab_rows_list: Vec<Row> = tab_rows(tab)
        .into_iter()
        // Profile rows live in the profile editor under the cards.
        .filter(|row| !row.entry.dotted_key.starts_with("profiles."))
        .filter(|row| gate::setting_shown(row.entry.dotted_key, remote_host.is_some()))
        .filter(|row| beginner_gate::setting_shown(row.entry.dotted_key, beginner))
        .collect();
    let grouped = group_rows_by_name(&tab_rows_list);

    let mut sections: Vec<AnyElement> = Vec::new();
    if let Some(host) = remote_host {
        sections.push(render_remote_window_note(&host, theme));
    }

    match tab {
        SettingsTab::Appearance => {
            sections.push(render_theme_section(view, theme, cx));
            if !beginner {
                sections.push(render_picker_view_section(view, theme, cx));
            }
        }
        SettingsTab::Model => {
            sections.push(render_profiles_section(view, grid_cols, window, theme, cx));
        }
        SettingsTab::Providers => {
            sections.push(render_providers_section(view, theme, cx));
        }
        SettingsTab::Network => sections.push(render_network_status(view, theme, cx)),
        SettingsTab::Input
        | SettingsTab::Remote
        | SettingsTab::Updates
        | SettingsTab::Privacy
        | SettingsTab::Disk
        | SettingsTab::Context
        | SettingsTab::Files
        | SettingsTab::Shell
        | SettingsTab::Tools
        | SettingsTab::Plugins => {}
    }

    for (group_name, rows) in grouped {
        if tab == SettingsTab::Tools && group_name == "MCP" {
            sections.push(render_mcp_section(view, theme, cx));
        }

        let row_els: Vec<AnyElement> = rows
            .into_iter()
            .map(|row| {
                render_setting_row(
                    view,
                    row,
                    SettingRowOpts {
                        show_tab: false,
                        hide_key: beginner,
                        hit: None,
                    },
                    window,
                    theme,
                    cx,
                )
            })
            .collect();

        sections.push(
            div()
                .flex()
                .flex_col()
                .gap(theme.spacing.s4)
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_11)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_dim)
                        .child(settings_catalog::group_name(group_name)),
                )
                .child(div().flex().flex_col().children(row_els))
                .into_any_element(),
        );
    }

    match tab {
        SettingsTab::Tools => {
            sections.push(render_rules_section_interactive(
                view,
                &view.rules_draft,
                theme,
                cx,
                |this, op: RulesDraftOp, window, cx| {
                    if let Some(action) = this.rules_draft.apply(op, window, cx) {
                        this.emit_action(action, cx);
                    }
                },
            ));
        }
        SettingsTab::Input => {
            if !beginner {
                sections.push(render_keys_section(view, grid_cols, theme, cx));
            }
        }
        SettingsTab::Shell => {
            sections.push(render_daemon_section(view, theme, cx));
            sections.extend(render_cli_section(view, theme, cx));
        }
        SettingsTab::Network => sections.push(render_network_lists(view, theme, cx)),
        SettingsTab::Remote => sections.push(render_remote_section(view, theme, cx)),
        SettingsTab::Updates => sections.push(render_update_section(view, theme, cx)),
        SettingsTab::Privacy => sections.push(render_privacy_section(view, theme, cx)),
        SettingsTab::Disk => sections.push(render_disk_section(view, theme, cx)),
        SettingsTab::Appearance
        | SettingsTab::Model
        | SettingsTab::Context
        | SettingsTab::Files
        | SettingsTab::Providers
        | SettingsTab::Plugins => {}
    }

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s24)
        .children(sections)
        .into_any_element()
}

/// Above every page of a remote window: whose settings these are.
fn render_remote_window_note(host: &str, theme: &Theme) -> AnyElement {
    div()
        .px(theme.spacing.s12)
        .py(theme.spacing.s8)
        .rounded(theme.radii.sm)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.surface_2)
        .text_size(theme.font_sizes.fs_12)
        .text_color(theme.fg_dim)
        .child(t!("settings-remote-note", host = host))
        .into_any_element()
}

fn group_rows_by_name(rows: &[Row]) -> Vec<(&'static str, Vec<Row>)> {
    let mut out: Vec<(&'static str, Vec<Row>)> = Vec::new();
    for &row in rows {
        match out.last_mut() {
            Some((name, list)) if *name == row.group => list.push(row),
            _ => out.push((row.group, vec![row])),
        }
    }
    out
}

fn tab_icon(tab: SettingsTab, color: gpui::Hsla, size: gpui::Pixels) -> AnyElement {
    match tab {
        SettingsTab::Appearance => palette_icon(color, size).into_any_element(),
        SettingsTab::Model => cpu_icon(color, size).into_any_element(),
        SettingsTab::Input => keyboard_icon(color, size).into_any_element(),
        SettingsTab::Context => layers_icon(color, size).into_any_element(),
        SettingsTab::Files => file_text_icon(color, size).into_any_element(),
        SettingsTab::Shell => terminal_icon(color, size).into_any_element(),
        SettingsTab::Tools => tool_icon(color, size).into_any_element(),
        SettingsTab::Providers => cloud_icon(color, size).into_any_element(),
        SettingsTab::Network => globe_icon(color, size).into_any_element(),
        SettingsTab::Remote => phone_icon(color, size).into_any_element(),
        SettingsTab::Updates => arrow_down_icon(color, size).into_any_element(),
        SettingsTab::Privacy => lock_icon(color, size).into_any_element(),
        SettingsTab::Disk => server_icon(color, size).into_any_element(),
        SettingsTab::Plugins => plug_icon(color, size).into_any_element(),
    }
}

#[cfg(test)]
#[path = "settings_render_tests.rs"]
mod settings_render_tests;
