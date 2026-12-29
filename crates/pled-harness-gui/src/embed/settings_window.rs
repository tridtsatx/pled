//! Pled Harness's own settings window, which an embedded panel opens unless the host shows settings
//! itself ([`SettingsRequest::open_in_harness_window`](super::SettingsRequest)).

use std::collections::{HashMap, HashSet};

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Entity, EntityId, FocusHandle, Focusable, Global, Subscription,
    TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, div, px, size,
};
use pled_harness_config::registry::SettingsTab;
use pled_harness_i18n::t;

use crate::app::AppModel;
use crate::shell::settings_pane::{SettingsPane, SettingsPaneEvent};
use crate::theme::ActiveTheme as _;

/// The settings windows by the app model (one per panel) they belong to: the open ones, and the
/// panels whose window the platform has not created yet (opening a window is asynchronous).
#[derive(Default)]
struct OpenWindows {
    open: HashMap<EntityId, WindowHandle<SettingsWindow>>,
    opening: HashSet<EntityId>,
}

impl Global for OpenWindows {}

/// Root view of the settings window.
pub(crate) struct SettingsWindow {
    pane: Entity<SettingsPane>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl SettingsWindow {
    fn new(
        app: Entity<AppModel>,
        tab: SettingsTab,
        focus_key: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let app_id = app.entity_id();
        let pane = cx.new(|cx| {
            let mut pane = SettingsPane::new(app, tab, window, cx);
            if let Some(key) = focus_key {
                pane.jump_to_key(tab, key, window, cx);
            }
            pane
        });
        let subscriptions = vec![
            cx.subscribe_in(
                &pane,
                window,
                |_, _, event: &SettingsPaneEvent, window, _| {
                    if matches!(event, SettingsPaneEvent::Close) {
                        window.remove_window();
                    }
                },
            ),
            cx.on_release(move |_, cx| {
                if cx.has_global::<OpenWindows>() {
                    cx.global_mut::<OpenWindows>().open.remove(&app_id);
                }
            }),
        ];
        Self {
            pane,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }
}

impl Focusable for SettingsWindow {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .id("pled-settings-window")
            .track_focus(&self.focus_handle)
            .size_full()
            .overflow_hidden()
            .bg(theme.bg)
            .text_color(theme.fg)
            .font_family(theme.fonts.ui.clone())
            .child(self.pane.clone())
    }
}

/// Opens the settings window of `app` on `tab`; one already open for that app is brought to the
/// front and switched to `tab`.
#[allow(dead_code)]
pub(crate) fn open(app: Entity<AppModel>, tab: SettingsTab, cx: &mut App) {
    open_at(app, tab, None, cx);
}

/// Opens the settings window of `app` on `tab`, optionally jumping straight to `focus_key`.
pub(crate) fn open_at(
    app: Entity<AppModel>,
    tab: SettingsTab,
    focus_key: Option<&'static str>,
    cx: &mut App,
) {
    let key = app.entity_id();
    let existing = cx
        .try_global::<OpenWindows>()
        .and_then(|windows| windows.open.get(&key).copied());
    if let Some(handle) = existing {
        let shown = handle.update(cx, |root, window, cx| {
            root.pane.update(cx, |pane, cx| {
                if let Some(fk) = focus_key {
                    pane.jump_to_key(tab, fk, window, cx);
                } else {
                    pane.select_tab(tab, window, cx);
                }
            });
            window.activate_window();
        });
        if shown.is_ok() {
            return;
        }
    }
    // A request for this panel that has not been answered yet is the window the user asked for.
    if !cx.default_global::<OpenWindows>().opening.insert(key) {
        return;
    }
    let bounds = Bounds::centered(None, size(px(980.0), px(720.0)), cx);
    crate::open_window::open(
        cx,
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(
                    t!(
                        "shell-settings-window-title",
                        product = crate::window_title::PRODUCT
                    )
                    .into(),
                ),
                ..TitlebarOptions::default()
            }),
            ..WindowOptions::default()
        },
        move |window, cx| cx.new(|cx| SettingsWindow::new(app, tab, focus_key, window, cx)),
        move |opened, cx| {
            let windows = cx.default_global::<OpenWindows>();
            windows.opening.remove(&key);
            match opened {
                Ok(handle) => {
                    windows.open.insert(key, handle);
                }
                Err(error) => log::error!("failed to open the settings window: {error:#}"),
            }
        },
    )
    .detach();
}
