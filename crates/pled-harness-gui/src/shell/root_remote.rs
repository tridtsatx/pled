//! The shell's way to a remote host: "Connect to a remote Pled Harness…" in the palette opens
//! the connect dialog, whose host gets a main window of its own (the standalone app only; an
//! embedding host has its own windows).

use gpui::Context;
use pled_harness_i18n::t;

use crate::embed::Hosting;
use crate::overlays::palette::{PaletteCategory, PaletteItem};

use super::root::Shell;

/// The palette id of the entry.
pub(super) const CONNECT_REMOTE: &str = "connect_remote";

impl Shell {
    /// The palette entry, where a window for another host can be opened.
    pub(super) fn connect_remote_palette_item(&self) -> Option<PaletteItem> {
        let standalone =
            cfg!(feature = "standalone") && matches!(self.hosting, Hosting::Standalone);
        standalone.then(|| {
            PaletteItem::new(
                format!("action:{CONNECT_REMOTE}"),
                t!("shell-palette-connect-remote-title"),
                PaletteCategory::Action,
            )
            .description(t!("shell-palette-connect-remote-desc"))
        })
    }

    /// Opens the connect dialog for a new host window.
    pub(super) fn open_connect_remote(&mut self, cx: &mut Context<Self>) {
        #[cfg(feature = "standalone")]
        {
            let (template, runtime) = {
                let app = self.app.read(cx);
                let template = app.remote_window_options();
                (template, app.rt_handle.clone())
            };
            crate::remote::dialog::open(template, runtime, None, cx);
        }
        #[cfg(not(feature = "standalone"))]
        let _ = cx;
    }
}
