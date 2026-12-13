//! The one window of Pled Setup: install (version, place, extras, progress, launch) or, with
//! `--uninstall`, uninstall. Opening it needs a platform (`gpui_platform`, Windows only); the
//! view itself is plain GPUI and builds everywhere.

mod render;
pub mod style;
mod view;

use std::borrow::Cow;

use gpui::{App, AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use pled_harness_i18n::t;

pub use crate::plan::Mode;
pub use view::{Setup, SetupView};

/// The faces the window draws with, from the app's own font files.
const FONTS: [&[u8]; 3] = [
    include_bytes!("../../../pled-harness-gui/assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"),
    include_bytes!("../../../pled-harness-gui/assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf"),
    include_bytes!(
        "../../../pled-harness-gui/assets/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf"
    ),
];

/// Opens the window; the app quits when it closes.
pub fn open(setup: Setup, cx: &mut App) {
    if let Err(error) = cx
        .text_system()
        .add_fonts(FONTS.iter().map(|face| Cow::Borrowed(*face)).collect())
    {
        // Embedded, known-good files: the window falls back to the system faces.
        eprintln!("pled-installer: fonts not registered: {error:#}");
    }
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    let bounds = Bounds::centered(None, size(px(560.0), px(470.0)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(t!("installer-window-title").into()),
            ..Default::default()
        }),
        is_resizable: false,
        is_minimizable: true,
        app_id: Some("Pled.Setup".to_owned()),
        ..Default::default()
    };
    let opening = cx.open_window(options, move |window, cx| {
        cx.new(|cx| SetupView::new(setup, window, cx))
    });
    cx.spawn(async move |cx| {
        if let Err(error) = opening.await {
            eprintln!("pled-installer: cannot open the window: {error:#}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}
