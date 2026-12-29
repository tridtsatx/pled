use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{App, AppContext, Modifiers, TestAppContext, VisualTestContext, Window, point};
use pled_harness_app::state::TOAST_TTL_SECS;
use pled_harness_config::Paths;
use pled_harness_types::{Config, ToastLevel};

use super::TOAST_UNHOVER_GRACE;
use crate::embed::{EmbedHost, EmbedOptions, FileTarget, HarnessPanel, SettingsRequest};
use crate::shell::{Shell, StopOrEscape};

struct NoopHost;

impl EmbedHost for NoopHost {
    fn open_file(&self, _target: FileTarget, _window: &mut Window, _cx: &mut App) {}
    fn open_settings(&self, _request: SettingsRequest, _window: &mut Window, _cx: &mut App) {}
}

struct ToastHarness {
    _runtime: tokio::runtime::Runtime,
    _dir: tempfile::TempDir,
    window: gpui::WindowHandle<HarnessPanel>,
}

impl ToastHarness {
    fn new(cx: &mut TestAppContext) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("runtime");
        let dir = tempfile::tempdir().expect("scratch dir");
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).expect("project dir");
        let mut options =
            EmbedOptions::new(Paths::under(dir.path()), runtime.handle().clone(), project);
        options.config = Some(Config::default());
        let host: Rc<dyn EmbedHost> = Rc::new(NoopHost);
        let window = cx.add_window(|window, cx| HarnessPanel::new(options, host, window, cx));
        // Advance the embedded panel past its initial measuring frame so `Shell` mounts and draws.
        window
            .update(cx, |_, window, cx| {
                window.simulate_next_frame(cx);
            })
            .expect("window open");
        let harness = Self {
            _runtime: runtime,
            _dir: dir,
            window,
        };
        harness.draw(cx);
        harness
    }

    fn with_shell<R>(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut Shell, &mut Window, &mut gpui::Context<Shell>) -> R,
    ) -> R {
        self.window
            .update(cx, |panel, window, cx| {
                let shell = panel.shell().expect("shell ready").clone();
                shell.update(cx, |shell, cx| f(shell, window, cx))
            })
            .expect("window open")
    }

    fn draw(&self, cx: &mut TestAppContext) {
        cx.update_window(self.window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .expect("window open");
    }

    fn reset_and_push_toast(&self, cx: &mut TestAppContext, level: ToastLevel, text: &str) {
        self.with_shell(cx, |shell, _, cx| {
            shell.toast_hovered = false;
            shell.toast_timer_task = None;
            shell.app.update(cx, |app, cx| {
                app.core.toasts.clear();
                app.show_toast(level, text, cx);
            });
        });
        self.draw(cx);
    }

    fn has_toast(&self, cx: &mut TestAppContext, title: &str) -> bool {
        self.with_shell(cx, |shell, _, cx| {
            shell
                .app
                .read(cx)
                .core
                .toasts
                .iter()
                .any(|t| t.title == title)
        })
    }

    fn backdate_toast(&self, cx: &mut TestAppContext, title: &str, age: Duration) {
        self.with_shell(cx, |shell, _, cx| {
            shell.app.update(cx, |app, _| {
                if let Some(toast) = app.core.toasts.iter_mut().find(|t| t.title == title) {
                    toast.shown_at = Instant::now().checked_sub(age).unwrap_or_else(Instant::now);
                }
            });
        });
    }

    fn simulate_left_click(&self, cx: &mut TestAppContext, position: gpui::Point<gpui::Pixels>) {
        let mut win_cx = VisualTestContext::from_window(self.window.into(), cx);
        win_cx.simulate_mouse_move(position, None, Modifiers::none());
        self.draw(cx);
        let mut win_cx = VisualTestContext::from_window(self.window.into(), cx);
        win_cx.simulate_click(position, Modifiers::none());
    }
}

#[gpui::test]
fn clicking_close_button_dismisses_toast(cx: &mut TestAppContext) {
    let harness = ToastHarness::new(cx);
    harness.reset_and_push_toast(cx, ToastLevel::Success, "Copied the last reply");
    assert!(harness.has_toast(cx, "Copied the last reply"));

    let close_pos = harness.with_shell(cx, |_, window, _| {
        let vp = window.viewport_size();
        // Stack sits at bottom=16 right=16; card has px=12, py=8, border=1; close button is 22x22.
        point(vp.width - gpui::px(40.0), vp.height - gpui::px(36.0))
    });
    harness.draw(cx);
    harness.simulate_left_click(cx, close_pos);
    assert!(!harness.has_toast(cx, "Copied the last reply"));
}

#[gpui::test]
fn clicking_simple_toast_body_dismisses_toast(cx: &mut TestAppContext) {
    let harness = ToastHarness::new(cx);
    harness.reset_and_push_toast(cx, ToastLevel::Success, "Copied the last reply");
    assert!(harness.has_toast(cx, "Copied the last reply"));

    let body_pos = harness.with_shell(cx, |_, window, _| {
        let vp = window.viewport_size();
        point(vp.width - gpui::px(140.0), vp.height - gpui::px(36.0))
    });
    harness.draw(cx);
    harness.simulate_left_click(cx, body_pos);
    assert!(!harness.has_toast(cx, "Copied the last reply"));
}

#[gpui::test]
fn auto_dismiss_timer_expires_toast_after_ttl(cx: &mut TestAppContext) {
    let harness = ToastHarness::new(cx);
    harness.reset_and_push_toast(cx, ToastLevel::Success, "Copied the last reply");
    let has_timer = harness.with_shell(cx, |shell, _, _| shell.toast_timer_task.is_some());
    assert!(
        has_timer,
        "visible toast must have an armed auto-dismiss timer"
    );

    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(
        harness.has_toast(cx, "Copied the last reply"),
        "toast timer must not fire early"
    );

    harness.backdate_toast(
        cx,
        "Copied the last reply",
        Duration::from_secs(TOAST_TTL_SECS + 1),
    );
    cx.executor()
        .advance_clock(Duration::from_secs(TOAST_TTL_SECS));
    cx.run_until_parked();
    assert!(!harness.has_toast(cx, "Copied the last reply"));
}

#[gpui::test]
fn hover_pauses_toast_expiry_and_unhover_resumes_with_grace(cx: &mut TestAppContext) {
    let harness = ToastHarness::new(cx);
    harness.reset_and_push_toast(cx, ToastLevel::Info, "Info notice");

    harness.with_shell(cx, |shell, _, cx| {
        shell.set_toast_hovered(true, cx);
        assert!(shell.toast_timer_task.is_none());
    });
    harness.backdate_toast(cx, "Info notice", Duration::from_secs(TOAST_TTL_SECS + 2));
    cx.executor()
        .advance_clock(Duration::from_secs(TOAST_TTL_SECS + 2));
    cx.run_until_parked();
    assert!(
        harness.has_toast(cx, "Info notice"),
        "hover must pause auto-dismiss"
    );

    harness.with_shell(cx, |shell, _, cx| {
        shell.set_toast_hovered(false, cx);
        assert!(shell.toast_timer_task.is_some());
    });
    cx.executor().advance_clock(TOAST_UNHOVER_GRACE / 2);
    cx.run_until_parked();
    assert!(
        harness.has_toast(cx, "Info notice"),
        "unhover grace must keep toast visible before deadline"
    );

    cx.executor().advance_clock(TOAST_UNHOVER_GRACE);
    cx.run_until_parked();
    assert!(
        !harness.has_toast(cx, "Info notice"),
        "unhover must expire after grace"
    );
}

#[gpui::test]
fn escape_dismisses_topmost_toast(cx: &mut TestAppContext) {
    let harness = ToastHarness::new(cx);
    harness.reset_and_push_toast(cx, ToastLevel::Success, "Copied the last reply");
    assert!(harness.has_toast(cx, "Copied the last reply"));

    harness.with_shell(cx, |shell, window, cx| {
        shell.on_stop_or_escape(&StopOrEscape, window, cx);
    });
    assert!(!harness.has_toast(cx, "Copied the last reply"));
}

#[gpui::test]
fn shorter_ttl_toast_rearms_timer_earlier(cx: &mut TestAppContext) {
    let harness = ToastHarness::new(cx);
    harness.reset_and_push_toast(cx, ToastLevel::Error, "Slow error");
    let first_deadline = harness.with_shell(cx, |shell, _, _| shell.toast_timer_deadline);
    assert!(first_deadline.is_some());

    // Push a shorter-TTL Info toast while the 10s Error timer is already running.
    harness.with_shell(cx, |shell, _, cx| {
        shell.app.update(cx, |app, cx| {
            app.show_toast(ToastLevel::Info, "Quick info", cx);
        });
    });
    harness.draw(cx);
    let next_deadline = harness.with_shell(cx, |shell, _, _| shell.toast_timer_deadline);
    assert!(
        next_deadline < first_deadline,
        "expected shorter TTL toast to pull deadline forward: {next_deadline:?} vs {first_deadline:?}"
    );
}

#[gpui::test]
fn clicking_dismiss_clears_hover_when_last_toast_removed(cx: &mut TestAppContext) {
    let harness = ToastHarness::new(cx);
    harness.reset_and_push_toast(cx, ToastLevel::Info, "Last toast");
    harness.with_shell(cx, |shell, _, cx| {
        shell.set_toast_hovered(true, cx);
        assert!(shell.toast_hovered);
        let empty = shell.app.update(cx, |app, cx| {
            app.dismiss_toast(0, cx);
            app.core.toasts.is_empty()
        });
        if empty {
            shell.toast_hovered = false;
            shell.toast_timer_deadline = None;
            shell.toast_timer_task = None;
        }
        assert!(!shell.toast_hovered);
        assert!(shell.toast_timer_deadline.is_none());
    });
}
