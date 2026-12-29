use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui::prelude::*;
use gpui::{
    Context, ExternalDragPayload, FileDragPaths, Modifiers, MouseButton, Render, TestAppContext,
    VisualTestContext, Window, div, point, px,
};

use super::{DraggedFile, absolute_local_path, attach_external_file_drag};

#[test]
fn rejects_relative_and_remote_paths() {
    assert!(DraggedFile::new(PathBuf::from("src/main.rs"), false).is_none());
    assert!(absolute_local_path("src/main.rs", false).is_none());
    assert!(absolute_local_path("/tmp/demo.png", true).is_none());
}

#[test]
fn builds_external_file_drag_payload_for_absolute_paths() {
    let path = PathBuf::from("/tmp/example-dir/photo.png");
    let dragged = DraggedFile::new(path.clone(), false).expect("absolute path");
    assert_eq!(dragged.label.as_ref(), "photo.png");
    assert!(!dragged.is_dir);
    assert_eq!(
        dragged.external_payload(),
        ExternalDragPayload::Files(FileDragPaths::new([(path, false)]))
    );
}

struct DragClickProbe {
    clicks: Arc<AtomicUsize>,
    path: PathBuf,
}

impl Render for DragClickProbe {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let clicks = self.clicks.clone();
        let chip = attach_external_file_drag(
            div().id("drag-click-probe").size(px(120.0)),
            Some(self.path.clone()),
            false,
            true,
        )
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .on_click(move |_, _, _| {
            clicks.fetch_add(1, Ordering::SeqCst);
        });
        div().size_full().child(chip)
    }
}

#[gpui::test]
fn stop_prop_mouse_down_keeps_both_click_and_drag_working(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::theme::Theme::init(crate::theme::ThemeMode::Dark, cx);
    });
    let clicks = Arc::new(AtomicUsize::new(0));
    let clicks_ref = clicks.clone();
    let path = PathBuf::from("/tmp/example-drag.txt");
    let window = cx.add_window(move |_window, _cx| DragClickProbe {
        clicks: clicks_ref,
        path,
    });
    let mut win_cx = VisualTestContext::from_window(window.into(), cx);
    win_cx.simulate_click(point(px(20.0), px(20.0)), Modifiers::none());
    assert_eq!(
        clicks.load(Ordering::SeqCst),
        1,
        "plain click must still fire on_click"
    );

    // Press and drag past threshold: active drag must become DraggedFile.
    win_cx.simulate_mouse_down(
        point(px(20.0), px(20.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    win_cx.simulate_mouse_move(
        point(px(60.0), px(20.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    let has_dragged_file = win_cx.read(|cx| cx.has_active_drag());
    assert!(
        has_dragged_file,
        "dragging past threshold must start a DraggedFile drag"
    );
    win_cx.simulate_mouse_up(
        point(px(60.0), px(20.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
}
