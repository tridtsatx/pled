//! Additional tab sections for [`super::SettingsView`]: Keybindings, Daemon status, and Rules.

use std::collections::HashMap;

use gpui::prelude::*;
use gpui::{AnyElement, Context, div, px};
use pled_harness_i18n::t;

use crate::overlays::shortcuts::ShortcutEntry;
use crate::theme::Theme;
use crate::widgets::{Button, KbdGroup};

use super::settings::SettingsView;
use super::settings_dynamic::{DynamicRowTarget, SettingsFocusTarget, decorate_focus_target};
use super::settings_logic::SettingsAction;
use super::settings_sections::section_heading;

pub(super) fn render_keys_section(
    view: &SettingsView,
    cols: u16,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let shortcuts = &view.input.shortcuts;
    let mut section_order: Vec<(String, Vec<&ShortcutEntry>)> = Vec::new();
    let mut by_name: HashMap<&str, usize> = HashMap::new();
    for entry in shortcuts {
        if let Some(&idx) = by_name.get(entry.section.as_ref()) {
            section_order[idx].1.push(entry);
        } else {
            let idx = section_order.len();
            by_name.insert(entry.section.as_ref(), idx);
            section_order.push((entry.section.to_string(), vec![entry]));
        }
    }

    let groups: Vec<AnyElement> = section_order
        .into_iter()
        .map(|(section, entries)| {
            let rows: Vec<AnyElement> = entries
                .into_iter()
                .map(|entry| {
                    let mut chords: Vec<AnyElement> = Vec::new();
                    for (ix, chord) in entry.chords.iter().enumerate() {
                        if ix > 0 {
                            chords.push(
                                div()
                                    .text_size(theme.font_sizes.fs_11)
                                    .text_color(theme.fg_faint)
                                    .child(t!("settings-sections-keys-or"))
                                    .into_any_element(),
                            );
                        }
                        chords.push(KbdGroup::new(chord.iter().cloned()).into_any_element());
                    }

                    let row_el = div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s8)
                        .min_h(theme.layout.row_h)
                        .border_b(theme.borders.thin)
                        .border_color(theme.line)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(theme.font_sizes.fs_13)
                                .text_color(theme.fg)
                                .truncate()
                                .child(entry.label.clone()),
                        )
                        .when_some(entry.note.clone(), |this, note| {
                            this.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(theme.font_sizes.fs_11)
                                    .text_color(theme.fg_faint)
                                    .child(note),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(theme.spacing.s4)
                                .children(chords),
                        )
                        .into_any_element();

                    decorate_focus_target(
                        row_el,
                        SettingsFocusTarget::Dynamic(DynamicRowTarget::Shortcut(
                            entry.label.to_string(),
                        )),
                        view,
                        theme,
                        cx,
                    )
                })
                .collect();

            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(section_heading(&section, theme))
                .children(rows)
                .into_any_element()
        })
        .collect();

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s12)
        .child(section_heading(
            &t!("settings-sections-keys-heading"),
            theme,
        ))
        .when(shortcuts.is_empty(), |this| {
            this.child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_dim)
                    .child(t!("settings-sections-keys-empty")),
            )
        })
        .when(!shortcuts.is_empty(), |this| {
            this.child(
                div()
                    .grid()
                    .grid_cols(cols)
                    .gap(theme.spacing.s20)
                    .children(groups),
            )
        })
        .into_any_element()
}

pub(super) fn render_daemon_section(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let daemon = view.input.daemon.as_ref();
    let config = &view.config;
    let socket_fallback = config
        .daemon
        .socket
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "$XDG_RUNTIME_DIR/pled/daemon.sock".to_owned());

    let idle_fallback = if config.daemon.idle_timeout_secs == 0 {
        t!("settings-sections-daemon-idle-disabled")
    } else {
        t!(
            "settings-sections-daemon-idle-after",
            secs = config.daemon.idle_timeout_secs
        )
    };

    let (version, socket, memory, idle, log_path) = match daemon {
        Some(info) => {
            let ver = match info.protocol_version {
                Some(proto) => t!(
                    "settings-sections-daemon-version-protocol",
                    version = info.version.to_string(),
                    protocol = proto.to_string()
                ),
                None => info.version.to_string(),
            };
            (
                ver,
                info.socket_path.to_string(),
                info.memory_summary.to_string(),
                info.idle_shutdown.to_string(),
                info.log_path.to_string(),
            )
        }
        None => (
            pled_harness_config::DISPLAY_VERSION.to_owned(),
            socket_fallback,
            t!("settings-sections-daemon-not-connected"),
            idle_fallback,
            "~/.local/state/pled/daemon.log".to_owned(),
        ),
    };

    let kv_row = |label: String, value: String, mono: bool| {
        div()
            .flex()
            .flex_row()
            .items_baseline()
            .gap(theme.spacing.s12)
            .text_size(theme.font_sizes.fs_13)
            .child(
                div()
                    .w(px(120.0))
                    .flex_shrink_0()
                    .text_color(theme.fg_dim)
                    .child(label),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(theme.fg)
                    .when(mono, |this| {
                        this.font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_12)
                    })
                    .truncate()
                    .child(value),
            )
    };

    let card = div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .p(theme.spacing.s16)
        .bg(theme.surface)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .rounded(theme.radii.md)
        .child(section_heading(
            &t!("settings-sections-daemon-heading"),
            theme,
        ))
        .child(kv_row(
            t!("settings-sections-daemon-label-version"),
            version,
            false,
        ))
        .child(kv_row(
            t!("settings-sections-daemon-label-socket"),
            socket,
            true,
        ))
        .child(kv_row(
            t!("settings-sections-daemon-label-memory"),
            memory,
            false,
        ))
        .child(kv_row(
            t!("settings-sections-daemon-label-idle"),
            idle,
            false,
        ))
        .child(kv_row(
            t!("settings-sections-daemon-label-log"),
            log_path,
            true,
        ))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s8)
                .pt(theme.spacing.s4)
                .child(
                    Button::new(
                        "settings-daemon-restart",
                        t!("settings-sections-daemon-button-restart"),
                    )
                    .small()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.emit_action(SettingsAction::RestartDaemon, cx);
                    })),
                )
                .child(
                    Button::new(
                        "settings-daemon-log",
                        t!("settings-sections-daemon-button-log"),
                    )
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.emit_action(SettingsAction::OpenDaemonLog, cx);
                    })),
                ),
        )
        .into_any_element();

    decorate_focus_target(
        card,
        SettingsFocusTarget::Dynamic(DynamicRowTarget::Daemon),
        view,
        theme,
        cx,
    )
}
