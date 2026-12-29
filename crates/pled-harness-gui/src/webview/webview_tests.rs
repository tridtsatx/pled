use gpui::{Bounds, point, px, size};

use super::{WebViewBounds, is_allowed_preview_url};

#[test]
fn preview_url_allowlist_permits_web_file_and_blank_only() {
    assert!(is_allowed_preview_url("https://example.com"));
    assert!(is_allowed_preview_url("http://127.0.0.1:8080/app"));
    assert!(is_allowed_preview_url("file:///tmp/index.html"));
    assert!(is_allowed_preview_url("about:blank"));

    assert!(!is_allowed_preview_url("javascript:alert(1)"));
    assert!(!is_allowed_preview_url("data:text/html,<h1>hi</h1>"));
    assert!(!is_allowed_preview_url("chrome://settings"));
    assert!(!is_allowed_preview_url(""));
}

#[test]
fn webview_bounds_clamps_minimum_size_to_one_pixel() {
    let zero = Bounds::new(point(px(10.4), px(20.6)), size(px(0.0), px(-5.0)));
    assert_eq!(
        WebViewBounds::from_gpui(zero, 1.0),
        WebViewBounds {
            x: 10,
            y: 21,
            width: 1,
            height: 1,
        }
    );

    let normal = Bounds::new(point(px(500.0), px(40.0)), size(px(480.2), px(720.8)));
    assert_eq!(
        WebViewBounds::from_gpui(normal, 1.0),
        WebViewBounds {
            x: 500,
            y: 40,
            width: 480,
            height: 721,
        }
    );

    assert_eq!(
        WebViewBounds::from_gpui(normal, 1.5),
        WebViewBounds {
            x: 750,
            y: 60,
            width: 720,
            height: 1081,
        }
    );

    assert_eq!(
        WebViewBounds::from_gpui(normal, 0.0),
        WebViewBounds::from_gpui(normal, 1.0)
    );
}
