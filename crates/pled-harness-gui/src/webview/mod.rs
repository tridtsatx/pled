//! Embedded live WebView preview backend for the Activity rail (`--features webview`).
//!
//! On Linux, `wry` embeds WebKitGTK inside an X11/XWayland child window parented to
//! the GPUI window handle. When built without the feature or running on pure Wayland
//! without an X11 handle, [`LiveWebView`] reports [`WebViewStatus::Fallback`] so the
//! rail cleanly falls back to the existing headless screenshot preview.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{Bounds, Pixels, Window};
use pled_harness_i18n::t;

#[cfg(all(target_os = "linux", feature = "webview"))]
mod linux_wry;

#[cfg(test)]
#[path = "webview_tests.rs"]
mod webview_tests;

/// Window-relative physical device-pixel bounds sent to the native child WebView
/// (minimum 1×1 so Xlib never aborts on a zero-sized container window).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WebViewBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl WebViewBounds {
    pub fn from_gpui(bounds: Bounds<Pixels>, scale_factor: f32) -> Self {
        let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        Self {
            x: (f32::from(bounds.origin.x) * scale).round() as i32,
            y: (f32::from(bounds.origin.y) * scale).round() as i32,
            width: ((f32::from(bounds.size.width) * scale).round() as i32).max(1) as u32,
            height: ((f32::from(bounds.size.height) * scale).round() as i32).max(1) as u32,
        }
    }
}

/// Only local HTML files, HTTP(S) pages, and `about:blank` may load in the preview.
pub fn is_allowed_preview_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.eq_ignore_ascii_case("about:blank") {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("file://")
}

fn percent_decode_bytes(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = char::from(bytes[i + 1]).to_digit(16)?;
            let lo = char::from(bytes[i + 2]).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(out)
}

fn file_url_path(url: &str) -> Option<std::path::PathBuf> {
    let trimmed = url.trim();
    let rest = if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("file://") {
        &trimmed[7..]
    } else {
        return None;
    };
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let path_part = if let Some(after) = rest.strip_prefix('/') {
        format!("/{after}")
    } else if rest.len() >= 10 && rest[..10].eq_ignore_ascii_case("localhost/") {
        format!("/{}", &rest[10..])
    } else {
        return None;
    };
    let decoded = String::from_utf8(percent_decode_bytes(&path_part)?).ok()?;
    Some(std::path::PathBuf::from(decoded))
}

/// Restrict in-frame navigations so `http(s)://` previews can never navigate to `file://`,
/// and `file://` previews stay inside the opened file's canonicalized parent directory.
pub fn is_allowed_navigation(origin_url: &str, next_url: &str) -> bool {
    if !is_allowed_preview_url(next_url) {
        return false;
    }
    let next_lower = next_url.trim().to_ascii_lowercase();
    if !next_lower.starts_with("file://") {
        return true;
    }
    let origin_lower = origin_url.trim().to_ascii_lowercase();
    if !origin_lower.starts_with("file://") {
        return false;
    }
    let (Some(origin_path), Some(next_path)) = (file_url_path(origin_url), file_url_path(next_url))
    else {
        return false;
    };
    let Ok(canon_origin) = std::fs::canonicalize(&origin_path) else {
        return origin_path == next_path;
    };
    let Ok(canon_next) = std::fs::canonicalize(&next_path) else {
        return false;
    };
    if canon_next == canon_origin {
        return true;
    }
    canon_origin
        .parent()
        .is_some_and(|dir| canon_next.starts_with(dir))
}

/// Whether the live native WebView is running or fell back to the static screenshot preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebViewStatus {
    Active,
    Fallback(String),
}

/// Controller for the single live WebView slot docked inside the Activity rail.
pub struct LiveWebView {
    current_url: Arc<Mutex<String>>,
    loading: Arc<AtomicBool>,
    source_file: Option<String>,
    last_bounds: Option<WebViewBounds>,
    visible: bool,
    status: WebViewStatus,
    #[cfg(all(target_os = "linux", feature = "webview"))]
    inner: Option<linux_wry::WryChild>,
}

impl LiveWebView {
    /// Open a live WebView showing `url` inside `window`, falling back gracefully if
    /// the platform backend is unavailable or rejected the window handle.
    pub fn open(url: String, source_file: Option<String>, window: &mut Window) -> Self {
        let current_url = Arc::new(Mutex::new(url.clone()));
        let loading = Arc::new(AtomicBool::new(false));

        #[cfg(all(target_os = "linux", feature = "webview"))]
        let (inner, status) = if !is_allowed_preview_url(&url) {
            (
                None,
                WebViewStatus::Fallback(t!("transcript-preview-blocked-not-web")),
            )
        } else {
            match linux_wry::WryChild::new(
                window,
                &url,
                Arc::clone(&current_url),
                Arc::clone(&loading),
            ) {
                Ok(child) => (Some(child), WebViewStatus::Active),
                Err(linux_wry::WebViewError::WaylandUnsupported) => (
                    None,
                    WebViewStatus::Fallback(t!("shell-rail-webview-fallback-wayland")),
                ),
                Err(err) => (None, WebViewStatus::Fallback(err.to_string())),
            }
        };

        #[cfg(not(all(target_os = "linux", feature = "webview")))]
        let status = {
            let _ = window;
            WebViewStatus::Fallback(t!("shell-rail-webview-fallback-feature"))
        };

        Self {
            current_url,
            loading,
            source_file,
            last_bounds: None,
            visible: true,
            status,
            #[cfg(all(target_os = "linux", feature = "webview"))]
            inner,
        }
    }

    pub fn is_active(&self) -> bool {
        matches!(self.status, WebViewStatus::Active)
    }

    pub fn status(&self) -> &WebViewStatus {
        &self.status
    }

    pub fn current_url(&self) -> String {
        self.current_url
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn is_loading(&self) -> bool {
        self.loading.load(Ordering::Relaxed)
    }

    pub fn source_file(&self) -> Option<&str> {
        self.source_file.as_deref()
    }

    pub fn set_source_file(&mut self, source_file: Option<String>) {
        self.source_file = source_file;
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn navigate(&mut self, url: &str) -> bool {
        if !is_allowed_preview_url(url) {
            return false;
        }
        *self.current_url.lock().unwrap_or_else(|p| p.into_inner()) = url.to_owned();
        #[cfg(all(target_os = "linux", feature = "webview"))]
        if let Some(inner) = &self.inner {
            inner.load_url(url);
        }
        true
    }

    pub fn reload(&self) {
        #[cfg(all(target_os = "linux", feature = "webview"))]
        if let Some(inner) = &self.inner {
            inner.reload();
        }
    }

    pub fn go_back(&self) {
        #[cfg(all(target_os = "linux", feature = "webview"))]
        if let Some(inner) = &self.inner {
            inner.go_back();
        }
    }

    pub fn go_forward(&self) {
        #[cfg(all(target_os = "linux", feature = "webview"))]
        if let Some(inner) = &self.inner {
            inner.go_forward();
        }
    }

    pub fn toggle_devtools(&self) {
        #[cfg(all(target_os = "linux", feature = "webview"))]
        if let Some(inner) = &self.inner {
            inner.toggle_devtools();
        }
    }

    pub fn sync_bounds(&mut self, bounds: WebViewBounds, visible: bool) {
        if self.last_bounds != Some(bounds) {
            self.last_bounds = Some(bounds);
            #[cfg(all(target_os = "linux", feature = "webview"))]
            if let Some(inner) = &self.inner {
                inner.set_bounds(bounds);
            }
        }
        self.set_visible(visible);
    }

    pub fn set_visible(&mut self, visible: bool) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        #[cfg(all(target_os = "linux", feature = "webview"))]
        if let Some(inner) = &self.inner {
            inner.set_visible(visible);
        }
    }

    /// Process pending platform toolkit events while a live WebView is open.
    pub fn pump(&self) {
        #[cfg(all(target_os = "linux", feature = "webview"))]
        if self.inner.is_some() {
            linux_wry::pump_gtk();
        }
    }

    pub fn shutdown(&mut self) {
        #[cfg(all(target_os = "linux", feature = "webview"))]
        if let Some(mut inner) = self.inner.take() {
            inner.hide_and_flush();
        }
        self.visible = false;
    }
}

impl Drop for LiveWebView {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::{is_allowed_navigation, is_allowed_preview_url};

    #[test]
    fn navigation_blocks_http_to_file_and_parent_escape() {
        assert!(!is_allowed_preview_url("javascript:alert(1)"));
        assert!(!is_allowed_navigation(
            "https://example.com/",
            "file:///etc/passwd"
        ));
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("site");
        std::fs::create_dir_all(&dir).unwrap();
        let index = dir.join("index.html");
        let sibling = dir.join("about.html");
        let secret = tmp.path().join("secret.txt");
        std::fs::write(&index, "<h1>hi</h1>").unwrap();
        std::fs::write(&sibling, "<h1>about</h1>").unwrap();
        std::fs::write(&secret, "secret").unwrap();
        let origin = crate::files::links::file_url(&index.to_string_lossy());
        let sib_url = crate::files::links::file_url(&sibling.to_string_lossy());
        let sec_url = crate::files::links::file_url(&secret.to_string_lossy());
        assert!(is_allowed_navigation(&origin, &origin));
        assert!(is_allowed_navigation(&origin, &sib_url));
        assert!(!is_allowed_navigation(&origin, &sec_url));
        assert!(is_allowed_navigation(&origin, "https://example.com/"));
    }
}
