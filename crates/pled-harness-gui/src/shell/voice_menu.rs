//! Right-click context menu for the composer microphone button: select input device,
//! toggle Live mode / Noise suppression, pick STT model, or jump to voice settings.

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, EventEmitter, FocusHandle, Focusable, Pixels, Render, Window, div, px,
};
use pled_harness_i18n::t;

use crate::icons::{check_icon, mic_icon, settings_icon, sparkles_icon};
use crate::theme::ActiveTheme as _;
use crate::voice::AudioDevice;
use crate::widgets::{Popover, PopoverAlign, PopoverSide};

/// Events emitted by [`VoiceMenu`] back to [`super::Shell`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VoiceMenuEvent {
    Close,
    SelectDevice(Option<String>),
    ToggleLiveMode(bool),
    ToggleNoiseSuppression(bool),
    ChooseModel,
    OpenSettings,
}

/// Anchored popover for microphone device & voice settings selection.
pub struct VoiceMenu {
    anchor: Bounds<Pixels>,
    focus_handle: FocusHandle,
    devices: Option<Vec<AudioDevice>>,
    selected_device: Option<String>,
    live_mode: bool,
    noise_suppression: bool,
    _load_task: gpui::Task<()>,
}

impl EventEmitter<VoiceMenuEvent> for VoiceMenu {}

impl Focusable for VoiceMenu {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl VoiceMenu {
    pub fn new(
        anchor: Bounds<Pixels>,
        selected_device: Option<String>,
        live_mode: bool,
        noise_suppression: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let load_task = cx.spawn(async move |this, cx| {
            let devices = cx
                .background_executor()
                .spawn(async { crate::voice::list_input_devices() })
                .await;
            let _ = this.update(cx, |menu, cx| {
                menu.devices = Some(devices);
                cx.notify();
            });
        });
        Self {
            anchor,
            focus_handle,
            devices: None,
            selected_device,
            live_mode,
            noise_suppression,
            _load_task: load_task,
        }
    }
}

impl Render for VoiceMenu {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let entity_close = entity.clone();
        let selected = self.selected_device.clone();
        let live_mode = self.live_mode;
        let noise_suppression = self.noise_suppression;
        let devices = self.devices.clone();

        Popover::new("composer-voice-menu", self.anchor, move |window, cx| {
            let theme = cx.theme().clone();
            let viewport_w = f32::from(crate::frame::size(window, cx).width);
            let menu_w = (viewport_w - 24.0).clamp(220.0, 304.0);
            let section_label = |label: String| {
                div()
                    .px(theme.spacing.s8)
                    .pt(theme.spacing.s6)
                    .pb(theme.spacing.s2)
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_faint)
                    .child(label)
            };

            let mut menu = div()
                .w(px(menu_w))
                .py(theme.spacing.s4)
                .flex()
                .flex_col()
                .gap(px(1.0))
                .font_family(theme.fonts.ui.clone())
                .child(section_label(t!("shell-voice-menu-devices")));

            // System default option.
            let is_default = selected.as_deref().is_none_or(|s| s.trim().is_empty());
            let ent = entity.clone();
            menu = menu.child(menu_row(
                "voice-menu-dev-default",
                t!("settings-voice-device-default"),
                is_default,
                false,
                &theme,
                move |_window, cx| {
                    ent.update(cx, |_, cx| {
                        cx.emit(VoiceMenuEvent::SelectDevice(None));
                    });
                },
            ));

            match devices {
                None => {
                    menu = menu.child(
                        div()
                            .px(theme.spacing.s8)
                            .py(theme.spacing.s4)
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.fg_faint)
                            .child(t!("shell-viewer-loading")),
                    );
                }
                Some(list) => {
                    for (ix, dev) in list.into_iter().enumerate() {
                        let active = selected.as_deref() == Some(dev.id.as_str());
                        let dev_id = dev.id.clone();
                        let ent = entity.clone();
                        let label = if dev.is_default {
                            format!("{} ({})", dev.name, t!("settings-voice-device-default"))
                        } else {
                            dev.name
                        };
                        menu = menu.child(menu_row(
                            gpui::ElementId::Name(format!("voice-menu-dev-{ix}").into()),
                            label,
                            active,
                            false,
                            &theme,
                            move |_window, cx| {
                                ent.update(cx, |_, cx| {
                                    cx.emit(VoiceMenuEvent::SelectDevice(Some(dev_id.clone())));
                                });
                            },
                        ));
                    }
                }
            }

            let sep = || {
                div()
                    .my(theme.spacing.s4)
                    .h(px(1.0))
                    .w_full()
                    .bg(theme.line)
            };

            let ent_live = entity.clone();
            let ent_ns = entity.clone();
            let ent_model = entity.clone();
            let ent_settings = entity.clone();

            menu.child(sep())
                .child(menu_row(
                    "voice-menu-live-mode",
                    t!("shell-voice-menu-live-mode"),
                    live_mode,
                    true,
                    &theme,
                    move |_window, cx| {
                        ent_live.update(cx, |_, cx| {
                            cx.emit(VoiceMenuEvent::ToggleLiveMode(!live_mode));
                        });
                    },
                ))
                .child(menu_row(
                    "voice-menu-noise-suppression",
                    t!("shell-voice-menu-noise-suppression"),
                    noise_suppression,
                    true,
                    &theme,
                    move |_window, cx| {
                        ent_ns.update(cx, |_, cx| {
                            cx.emit(VoiceMenuEvent::ToggleNoiseSuppression(!noise_suppression));
                        });
                    },
                ))
                .child(sep())
                .child(action_row(
                    "voice-menu-choose-model",
                    sparkles_icon(theme.fg_dim, px(13.0)).into_any_element(),
                    t!("shell-voice-menu-choose-model"),
                    &theme,
                    move |_window, cx| {
                        ent_model.update(cx, |_, cx| {
                            cx.emit(VoiceMenuEvent::ChooseModel);
                        });
                    },
                ))
                .child(action_row(
                    "voice-menu-settings",
                    settings_icon(theme.fg_dim, px(13.0)).into_any_element(),
                    t!("shell-voice-menu-settings"),
                    &theme,
                    move |_window, cx| {
                        ent_settings.update(cx, |_, cx| {
                            cx.emit(VoiceMenuEvent::OpenSettings);
                        });
                    },
                ))
        })
        .preferred_side(PopoverSide::Top)
        .preferred_align(PopoverAlign::End)
        .offset(px(6.0))
        .padding(px(2.0))
        .on_close(move |_window, cx| {
            entity_close.update(cx, |_, cx| {
                cx.emit(VoiceMenuEvent::Close);
            });
        })
    }
}

fn menu_row(
    id: impl Into<gpui::ElementId>,
    label: String,
    checked: bool,
    is_toggle: bool,
    theme: &crate::theme::Theme,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let icon_color = if checked {
        theme.accent_text
    } else {
        theme.fg_dim
    };
    div()
        .id(id)
        .w_full()
        .px(theme.spacing.s8)
        .py(theme.spacing.s4)
        .rounded(theme.radii.sm)
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s8)
        .text_size(theme.font_sizes.fs_12)
        .text_color(if checked { theme.fg_strong } else { theme.fg })
        .hover(|s| s.bg(theme.hover))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(
            div()
                .w(px(14.0))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(if checked {
                    check_icon(icon_color, px(12.0)).into_any_element()
                } else if !is_toggle {
                    mic_icon(theme.fg_faint, px(12.0)).into_any_element()
                } else {
                    div().size(px(12.0)).into_any_element()
                }),
        )
        .child(div().flex_1().min_w_0().truncate().child(label))
}

fn action_row(
    id: impl Into<gpui::ElementId>,
    icon: gpui::AnyElement,
    label: String,
    theme: &crate::theme::Theme,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w_full()
        .px(theme.spacing.s8)
        .py(theme.spacing.s4)
        .rounded(theme.radii.sm)
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s8)
        .text_size(theme.font_sizes.fs_12)
        .text_color(theme.fg)
        .hover(|s| s.bg(theme.hover))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(
            div()
                .w(px(14.0))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(icon),
        )
        .child(div().flex_1().min_w_0().truncate().child(label))
}
