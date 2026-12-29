//! Left sessions sidebar (`240 px` docked or slide-over drawer) grouped by project with
//! live status badges, New/Find buttons, and daemon status + Settings footer.

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{AnyElement, App, Pixels, Point, ScrollHandle, div, px};
use pled_harness_app::state::Connection;
use pled_harness_i18n::t;
use pled_harness_types::SessionId;
use pled_harness_types::time::now_ms;

use crate::icons::{layers_icon, plus_icon, search_icon, settings_icon, x_icon};
use crate::overlays::sessions::SessionEntry;
use crate::theme::ActiveTheme as _;
use crate::widgets::{IconButton, KbdGroup, Scrollbar};

use super::sidebar_groups::sidebar_groups;
use super::sidebar_rows::{RowClick, lineage_tooltip, render_group_header, render_session_row};
use super::sidebar_select::SidebarSelection;
use super::{UiArgCallback, UiCallback};

/// Callbacks wired from [`super::Shell`] into the sidebar.
pub struct SidebarActions {
    /// A click on a session row, with the modifiers it carried (select / toggle / range).
    pub on_row_click: UiArgCallback<RowClick>,
    /// Right-click on a session row: the session and the pointer position.
    pub on_session_menu: UiArgCallback<(SessionId, Point<Pixels>)>,
    /// Right-click on a project header: the project folder and the pointer position.
    pub on_project_menu: UiArgCallback<(PathBuf, Point<Pixels>)>,
    pub on_new_session: UiCallback,
    pub on_find_session: UiCallback,
    pub on_open_settings: UiCallback,
    pub on_close_drawer: Option<UiCallback>,
}

/// Snapshot rendered inside the sidebar.
pub struct SidebarModel<'a> {
    pub entries: &'a [SessionEntry],
    /// Pinned project folders in pin order.
    pub pinned_projects: &'a [PathBuf],
    pub selection: &'a SidebarSelection,
    pub connection: &'a Connection,
    pub daemon_version: Option<&'a str>,
    /// The remote host the window drives; `None` for the local daemon.
    pub remote: Option<&'a str>,
    pub is_drawer: bool,
    pub scroll_handle: ScrollHandle,
}

/// The sidebar footer's line: the link state, and in a remote window the host it leads to.
pub fn connection_label(
    connection: &Connection,
    daemon_version: Option<&str>,
    remote: Option<&str>,
) -> String {
    let state = match connection {
        Connection::Connected => daemon_version
            .map(|v| t!("shell-sidebar-daemon-version", version = v))
            .unwrap_or_else(|| t!("shell-sidebar-daemon-connected")),
        Connection::Connecting => t!("shell-sidebar-connecting"),
        Connection::Reconnecting { attempt } => {
            t!("shell-sidebar-reconnecting", attempt = *attempt)
        }
        Connection::Disconnected { .. } => t!("shell-sidebar-disconnected"),
    };
    match remote {
        Some(host) => t!("shell-sidebar-remote-state", host = host, state = state),
        None => state,
    }
}

/// Renders the left sessions sidebar.
pub fn render_sidebar(model: SidebarModel<'_>, actions: SidebarActions, cx: &App) -> AnyElement {
    render_sidebar_with_usage(model, actions, None, cx)
}

/// Renders the left sessions sidebar with an optional action row that opens the Usage view.
pub fn render_sidebar_with_usage(
    model: SidebarModel<'_>,
    actions: SidebarActions,
    on_open_usage: Option<UiCallback>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let groups = sidebar_groups(model.entries, model.pinned_projects);
    let now = now_ms();
    let on_new = actions.on_new_session;
    let on_find = actions.on_find_session;
    let on_settings = actions.on_open_settings;
    let on_click = actions.on_row_click;
    let on_menu = actions.on_session_menu;
    let on_project_menu = actions.on_project_menu;
    let on_close = actions.on_close_drawer;

    let conn_color = match model.connection {
        Connection::Connected => theme.green,
        Connection::Connecting | Connection::Reconnecting { .. } => theme.yellow,
        Connection::Disconnected { .. } => theme.red,
    };
    let conn_label = connection_label(model.connection, model.daemon_version, model.remote);

    div()
        .id("shell-sidebar")
        .w(theme.layout.sidebar_w)
        .h_full()
        .flex_shrink_0()
        .overflow_hidden()
        .border_r(theme.components.sidebar.border_width)
        .border_color(theme.components.sidebar.border_color)
        .bg(theme.components.sidebar.bg)
        .flex()
        .flex_col()
        .font_family(theme.fonts.ui.clone())
        // No brand header: the sidebar opens straight on its actions. In
        // drawer mode only the close button needs a row of its own.
        .when(model.is_drawer, |this| {
            this.when_some(on_close, |d, close| {
                d.child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .px(theme.spacing.s8)
                        .pt(theme.spacing.s8)
                        .child(
                            IconButton::new("sidebar-close-drawer", x_icon(theme.fg_dim, px(13.0)))
                                .small()
                                .on_click(move |_, window, cx| close(window, cx)),
                        ),
                )
            })
        })
        .child(
            div()
                .p(theme.spacing.s8)
                .flex()
                .flex_col()
                .gap(theme.spacing.s2)
                .child(render_sidebar_action_row(
                    "sidebar-new-session",
                    t!("shell-sidebar-new-session"),
                    plus_icon(theme.fg, px(15.0)),
                    Some(["Ctrl", "N"]),
                    on_new,
                    cx,
                ))
                .child(render_sidebar_action_row(
                    "sidebar-find-session",
                    t!("shell-sidebar-find-session"),
                    search_icon(theme.fg, px(15.0)),
                    Some(["Ctrl", "P"]),
                    on_find,
                    cx,
                ))
                .when_some(on_open_usage, |this, on_usage| {
                    this.child(render_sidebar_action_row(
                        "sidebar-usage",
                        t!("shell-sidebar-usage"),
                        layers_icon(theme.fg, px(15.0)),
                        None,
                        on_usage,
                        cx,
                    ))
                }),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(
                    div()
                        .id("sidebar-sessions-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&model.scroll_handle)
                        .child(
                            div()
                                .w_full()
                                .px(theme.spacing.s8)
                                .pb(theme.spacing.s8)
                                .flex()
                                .flex_col()
                                .gap(theme.spacing.s12)
                                .when(groups.is_empty(), |this| {
                                    this.child(
                                        div()
                                            .px(theme.spacing.s8)
                                            .py(theme.spacing.s12)
                                            .text_size(theme.font_sizes.fs_12)
                                            .text_color(theme.fg_faint)
                                            .child(t!("shell-sidebar-no-sessions")),
                                    )
                                })
                                .children(groups.into_iter().map(|group| {
                                    let rows: Vec<AnyElement> = group
                                        .rows
                                        .iter()
                                        .filter_map(|&ix| model.entries.get(ix))
                                        .map(|entry| {
                                            render_session_row(
                                                entry,
                                                now,
                                                model.selection.contains(&entry.meta.id),
                                                lineage_tooltip(entry, model.entries),
                                                on_click.clone(),
                                                on_menu.clone(),
                                                cx,
                                            )
                                        })
                                        .collect();
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .flex_col()
                                        .gap(theme.spacing.s2)
                                        .child(render_group_header(
                                            &group.kind,
                                            group.title,
                                            on_project_menu.clone(),
                                            cx,
                                        ))
                                        .children(rows)
                                })),
                        ),
                )
                .child(Scrollbar::vertical(
                    "sidebar-sessions-vbar",
                    model.scroll_handle,
                )),
        )
        .child(
            div()
                .h(px(36.0))
                .flex_shrink_0()
                .pl(theme.spacing.s16)
                .pr(theme.spacing.s6)
                .border_t(theme.borders.thin)
                .border_color(theme.line)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(theme.spacing.s6)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s6)
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .size(px(7.0))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(conn_color),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_dim)
                                .child(conn_label),
                        ),
                )
                .child(
                    IconButton::new(
                        "sidebar-footer-settings",
                        settings_icon(theme.fg_dim, px(15.0)),
                    )
                    .small()
                    .on_click(move |_, window, cx| on_settings(window, cx)),
                ),
        )
        .into_any_element()
}

fn render_sidebar_action_row(
    id: &'static str,
    label: impl Into<gpui::SharedString>,
    icon: impl IntoElement,
    keys: Option<[&'static str; 2]>,
    on_click: UiCallback,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .id(id)
        .h(theme.components.sidebar.height)
        .px(theme.components.sidebar.pad_x)
        .rounded(theme.components.sidebar.radius)
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s8)
        .cursor_pointer()
        .hover(|s| s.bg(theme.hover))
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(icon)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(theme.components.sidebar.font_size)
                .text_color(theme.fg)
                .child(label.into()),
        )
        .when_some(keys, |this, keys| this.child(KbdGroup::new(keys)))
        .into_any_element()
}

#[cfg(test)]
#[path = "sidebar_tests.rs"]
mod sidebar_tests;
