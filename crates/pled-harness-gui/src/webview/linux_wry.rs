//! Linux `wry` + WebKitGTK child-window backend (X11/XWayland only).

use std::ffi::c_ulong;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::Window;
use raw_window_handle::{
    HandleError, HasWindowHandle, RawWindowHandle, WindowHandle, XlibWindowHandle,
};
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{PageLoadEvent, Rect, WebView, WebViewBuilder};

use super::{WebViewBounds, is_allowed_navigation};

#[derive(Debug, thiserror::Error)]
pub(super) enum WebViewError {
    #[error("Wayland native window handle cannot host a child WebKitGTK view")]
    WaylandUnsupported,
    #[error("window handle unavailable: {0}")]
    Handle(String),
    #[error("webview creation failed: {0}")]
    Wry(String),
}

struct XlibParent(c_ulong);

impl HasWindowHandle for XlibParent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let handle = XlibWindowHandle::new(self.0);
        // SAFETY: `self.0` is an X11 window ID owned by the live parent GPUI `Window`,
        // and `WryChild` is dropped in `Shell`'s `on_release_in` before that window closes.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Xlib(handle)) })
    }
}

pub(super) fn pump_gtk() {
    if !gtk::is_initialized() {
        return;
    }
    while gtk::events_pending() {
        gtk::main_iteration_do(false);
    }
}

pub(super) struct WryChild {
    webview: WebView,
}

impl WryChild {
    pub(super) fn new(
        window: &mut Window,
        url: &str,
        current_url: Arc<Mutex<String>>,
        loading: Arc<AtomicBool>,
    ) -> Result<Self, WebViewError> {
        if !gtk::is_initialized() {
            return Err(WebViewError::Wry("GTK failed to initialize".into()));
        }
        let raw = HasWindowHandle::window_handle(window)
            .map_err(|e| WebViewError::Handle(format!("{e:?}")))?;
        let xid: c_ulong = match raw.as_raw() {
            RawWindowHandle::Xcb(xcb) => xcb.window.get().into(),
            RawWindowHandle::Xlib(xlib) => xlib.window,
            RawWindowHandle::Wayland(_) => return Err(WebViewError::WaylandUnsupported),
            other => {
                return Err(WebViewError::Handle(format!(
                    "unsupported window handle: {other:?}"
                )));
            }
        };
        let parent = XlibParent(xid);

        let nav_url = Arc::clone(&current_url);
        let origin_url = url.to_owned();
        let load_flag = Arc::clone(&loading);
        let webview = WebViewBuilder::new()
            .with_url(url)
            .with_incognito(true)
            .with_devtools(true)
            .with_visible(true)
            .with_bounds(Rect {
                position: PhysicalPosition::new(0, 0).into(),
                size: PhysicalSize::new(1, 1).into(),
            })
            .with_navigation_handler(move |next_url| {
                if !is_allowed_navigation(&origin_url, &next_url) {
                    return false;
                }
                *nav_url.lock().unwrap_or_else(|p| p.into_inner()) = next_url;
                true
            })
            .with_on_page_load_handler(move |event, _url| match event {
                PageLoadEvent::Started => load_flag.store(true, Ordering::Relaxed),
                PageLoadEvent::Finished => load_flag.store(false, Ordering::Relaxed),
            })
            .with_new_window_req_handler(|_url, _features| wry::NewWindowResponse::Deny)
            .build_as_child(&parent)
            .map_err(|e| WebViewError::Wry(e.to_string()))?;

        pump_gtk();
        Ok(Self { webview })
    }

    pub(super) fn load_url(&self, url: &str) {
        let _ = self.webview.load_url(url);
        pump_gtk();
    }

    pub(super) fn reload(&self) {
        let _ = self.webview.reload();
        pump_gtk();
    }

    pub(super) fn go_back(&self) {
        let _ = self.webview.go_back();
        pump_gtk();
    }

    pub(super) fn go_forward(&self) {
        let _ = self.webview.go_forward();
        pump_gtk();
    }

    pub(super) fn toggle_devtools(&self) {
        if self.webview.is_devtools_open() {
            self.webview.close_devtools();
        } else {
            self.webview.open_devtools();
        }
        pump_gtk();
    }

    pub(super) fn set_bounds(&self, bounds: WebViewBounds) {
        let _ = self.webview.set_bounds(Rect {
            position: PhysicalPosition::new(bounds.x, bounds.y).into(),
            size: PhysicalSize::new(bounds.width, bounds.height).into(),
        });
        pump_gtk();
    }

    pub(super) fn set_visible(&self, visible: bool) {
        let _ = self.webview.set_visible(visible);
        pump_gtk();
    }

    pub(super) fn hide_and_flush(&mut self) {
        let _ = self.webview.set_visible(false);
        pump_gtk();
    }
}

impl Drop for WryChild {
    fn drop(&mut self) {
        let _ = self.webview.set_visible(false);
        pump_gtk();
    }
}
