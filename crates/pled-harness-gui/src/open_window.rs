//! Opening a window is asynchronous in GPUI: `App::open_window` returns a task that resolves once
//! the platform has created the window, and dropping the task cancels the request.

use gpui::{App, Entity, Render, Task, Window, WindowHandle, WindowOptions};

/// Opens a window and hands the outcome to `done` once the platform has answered.
///
/// The returned task owns the request: keep it while the window is wanted (it resolves when
/// `done` has run), or `detach` it. Dropping it before it resolves cancels the window.
pub(crate) fn open<V: Render + 'static>(
    cx: &mut App,
    options: WindowOptions,
    build_root_view: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
    done: impl FnOnce(gpui::Result<WindowHandle<V>>, &mut App) + 'static,
) -> Task<()> {
    let opening = cx.open_window(options, build_root_view);
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| done(opened, cx));
    })
}
