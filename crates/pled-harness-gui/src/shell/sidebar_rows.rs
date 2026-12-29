//! Rows of the sidebar: a session row (status, title, age, selection highlight) and a group
//! header ("Pinned" or a project, right-clickable to pin it).

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{AnyElement, App, Modifiers, MouseButton, Pixels, Point, SharedString, div, px};
use pled_harness_i18n::t;
use pled_harness_types::SessionId;

use crate::icons::{folder_icon, git_branch_icon, pause_alert_icon, pin_icon};
use crate::overlays::common::format_age_ago;
use crate::overlays::sessions::{SessionEntry, SessionStatus};
use crate::theme::{ActiveTheme as _, ThemeMode, mix};
use crate::widgets::activity::{pulse, spinner};
use crate::widgets::spoiler::{Spoiler, spoiler_seed, spoiler_width_px};
use crate::widgets::tooltip::text_tooltip;

use super::UiArgCallback;
use super::sidebar_groups::GroupKind;

/// A left click on a session row.
#[derive(Clone, Debug)]
pub struct RowClick {
    pub id: SessionId,
    pub modifiers: Modifiers,
    pub position: Point<Pixels>,
}

/// The header of a sidebar group.
pub fn render_group_header(
    kind: &GroupKind,
    title: String,
    on_project_menu: UiArgCallback<(PathBuf, Point<Pixels>)>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (icon, project, pinned, text_color) = match kind {
        GroupKind::Pinned => (
            pin_icon(theme.fg_dim, px(13.0)).into_any_element(),
            None,
            false,
            theme.fg_dim,
        ),
        GroupKind::Project {
            cwd,
            pinned,
            active: true,
        } => (
            folder_icon(theme.accent_text, px(13.0)).into_any_element(),
            Some((cwd.clone(), true)),
            *pinned,
            theme.fg,
        ),
        GroupKind::Project {
            cwd,
            pinned,
            active: false,
        } => (
            folder_icon(theme.fg_dim, px(13.0)).into_any_element(),
            Some((cwd.clone(), false)),
            *pinned,
            theme.fg_dim,
        ),
    };
    let header_id = match &project {
        Some((cwd, true)) => {
            SharedString::from(format!("sidebar-active-project-{}", cwd.display()))
        }
        Some((cwd, false)) => SharedString::from(format!("sidebar-project-{}", cwd.display())),
        None => SharedString::new_static("sidebar-pinned-group"),
    };
    div()
        .id(header_id)
        .h(px(24.0))
        .flex_shrink_0()
        .px(theme.spacing.s8)
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s6)
        .text_size(theme.font_sizes.fs_12)
        .text_color(text_color)
        .child(icon)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(SharedString::from(title)),
        )
        .when(pinned, |this| {
            this.child(pin_icon(theme.fg_faint, px(11.0)))
        })
        .when_some(project, |this, (cwd, _)| {
            this.on_mouse_down(MouseButton::Right, move |event, window, cx| {
                cx.stop_propagation();
                on_project_menu((cwd.clone(), event.position), window, cx);
            })
        })
        .into_any_element()
}

/// Tooltip describing a cloned or branched session's parent lineage, if any.
pub fn lineage_tooltip(entry: &SessionEntry, all_entries: &[SessionEntry]) -> Option<String> {
    let parent_id = entry.meta.parent_session.as_ref()?;
    let parent_label = all_entries
        .iter()
        .find(|candidate| candidate.meta.id == *parent_id)
        .map(|parent| {
            if parent.spoilered {
                t!("shell-spoiler-hidden-title")
            } else {
                parent.meta.title()
            }
        })
        .unwrap_or_else(|| parent_id.as_str().to_owned());
    let tip = if entry.meta.branched_from_seq.is_some() {
        t!("shell-sidebar-branched-from", parent = parent_label)
    } else {
        t!("shell-sidebar-cloned-from", parent = parent_label)
    };
    Some(tip)
}

pub fn render_session_row(
    entry: &SessionEntry,
    now_ms: u64,
    selected: bool,
    lineage_tip: Option<String>,
    on_click: UiArgCallback<RowClick>,
    on_menu: UiArgCallback<(SessionId, Point<Pixels>)>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let id = entry.meta.id.clone();
    let menu_id = id.clone();
    let spoiler_id = id.clone();
    let lineage_id = id.clone();
    let title = entry.meta.title();
    let spoilered = entry.spoilered;
    let active = entry.is_current;
    // The daemon's "working" status is the liveness flag here: rows animate only then.
    let running = entry.status == SessionStatus::Running;
    let pulse_id = SharedString::from(format!("sidebar-pulse-{}", id.as_str()));

    let indicator: AnyElement = match entry.status {
        SessionStatus::Running => div()
            .w(px(14.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(spinner(
                SharedString::from(format!("sidebar-spin-{}", id.as_str())),
                theme.accent_text,
                px(12.0),
            ))
            .into_any_element(),
        SessionStatus::WaitingForInput => div()
            .w(px(14.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(pause_alert_icon(theme.yellow, px(13.0)))
            .into_any_element(),
        SessionStatus::Failed => div()
            .w(px(14.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(div().size(px(7.0)).rounded_full().bg(theme.red))
            .into_any_element(),
        SessionStatus::Idle => div()
            .w(px(14.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(div().size(px(5.0)).rounded_full().bg(if active {
                theme.accent_text
            } else if selected {
                theme.fg_dim
            } else {
                theme.line_strong
            }))
            .into_any_element(),
    };

    let (when_text, when_color) = if entry.status == SessionStatus::WaitingForInput {
        (t!("shell-sidebar-needs-you"), theme.yellow)
    } else {
        (
            format_age_ago(entry.meta.updated_at_ms, now_ms),
            if selected || active {
                theme.fg_dim
            } else {
                theme.fg_faint
            },
        )
    };

    let (sel_bg, sel_hover_bg) = match theme.mode {
        ThemeMode::Light => (
            mix(theme.sel, theme.accent, 0.08),
            mix(theme.sel, theme.accent, 0.13),
        ),
        ThemeMode::Dark => (
            mix(theme.sel, theme.accent, 0.14),
            mix(theme.sel, theme.accent, 0.20),
        ),
    };

    div()
        .id(SharedString::from(format!("sidebar-sess-{}", id.as_str())))
        .h(theme.layout.row_h)
        .flex_shrink_0()
        .px(theme.components.sidebar.pad_x)
        .rounded(theme.components.sidebar.radius)
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s6)
        .cursor_pointer()
        .bg(if selected {
            sel_bg
        } else if active {
            theme.sel
        } else {
            gpui::transparent_black()
        })
        .hover(|s| {
            s.bg(if selected {
                sel_hover_bg
            } else if active {
                theme.sel
            } else {
                theme.hover
            })
        })
        .on_click(move |event, window, cx| {
            let click = RowClick {
                id: id.clone(),
                modifiers: event.modifiers(),
                position: event.position(),
            };
            on_click(click, window, cx);
        })
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            on_menu((menu_id.clone(), event.position), window, cx);
        })
        .child(indicator)
        .child({
            let color = if active || selected {
                theme.fg_strong
            } else {
                theme.fg
            };
            let title_chars = title.chars().count();
            let title_el = div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(theme.components.sidebar.font_size)
                .text_color(color)
                .child(title);
            if spoilered {
                let seed = spoiler_seed(spoiler_id.as_str());
                let width = spoiler_width_px(title_chars, seed);
                Spoiler::new(
                    SharedString::from(format!("sidebar-spoiler-{}", spoiler_id.as_str())),
                    seed,
                    width,
                    px(14.0),
                    color,
                    title_el,
                )
                .fill_width(true)
                .into_any_element()
            } else if running {
                // Zed's thread item: the title of a working thread breathes.
                pulse(title_el, pulse_id).into_any_element()
            } else {
                title_el.into_any_element()
            }
        })
        .when_some(lineage_tip, |this, tip| {
            this.child(
                div()
                    .id(SharedString::from(format!(
                        "sidebar-lineage-{}",
                        lineage_id.as_str()
                    )))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .tooltip(text_tooltip(SharedString::from(tip)))
                    .child(git_branch_icon(theme.fg_faint, px(11.0))),
            )
        })
        .child(
            div()
                .flex_shrink_0()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(when_color)
                .whitespace_nowrap()
                .child(when_text),
        )
        .into_any_element()
}
