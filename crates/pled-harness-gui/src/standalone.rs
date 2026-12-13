//! The `pled` desktop app: its own window, runtime, logger and panic hook around one
//! [`HarnessPanel`](crate::embed::HarnessPanel). Everything here is what an embedding host does
//! for itself, which is why this module (and the platform backends it needs) is the
//! `standalone` feature.

use std::backtrace::Backtrace;
use std::panic::PanicHookInfo;
use std::sync::Once;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};

use pled_harness_i18n::t;
use tokio::runtime::Handle;

use crate::GuiOptions;
use crate::app::BridgeRuntime;
use crate::embed::HarnessPanel;

#[path = "render_metrics.rs"]
mod render_metrics;

/// Why the desktop GUI could not start.
#[derive(Debug, thiserror::Error)]
pub enum GuiError {
    /// A system library the window needs is missing. The binary loads them when a window is
    /// wanted, not at start-up, so the terminal UI and the daemon run without them.
    #[error("{}", t!("shell-gui-display-libraries", error = .0))]
    DisplayLibraries(String),
}

/// Checks that the system libraries the window needs (xkbcommon, and libxcb on X11) can be
/// loaded. [`run`] does it first; call it earlier to choose another front end.
pub fn check_runtime() -> Result<(), GuiError> {
    gpui_platform::check_display_libraries()
        .map_err(|error| GuiError::DisplayLibraries(format!("{error:#}")))
}

fn format_panic_report(info: &PanicHookInfo<'_>) -> String {
    let thread_name = std::thread::current()
        .name()
        .map(str::to_owned)
        .unwrap_or_else(|| "<unnamed>".to_owned());
    let payload = if let Some(msg) = info.payload().downcast_ref::<&str>() {
        *msg
    } else if let Some(msg) = info.payload().downcast_ref::<String>() {
        msg.as_str()
    } else {
        "<non-string panic payload>"
    };
    let location = match info.location() {
        Some(loc) => format!("{}:{}:{}", loc.file(), loc.line(), loc.column()),
        None => "<unknown location>".to_owned(),
    };
    let backtrace = Backtrace::force_capture();
    format!("GUI panic on thread '{thread_name}' at {location}: {payload}\n{backtrace}")
}

fn install_panic_hook() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let report = format_panic_report(info);
            log::error!(target: "pled_harness_gui::panic", "{report}");
            log::logger().flush();
            eprintln!("{report}");
            prev(info);
        }));
    });
}

fn ensure_client_logger(opts: &GuiOptions) {
    let log_level =
        pled_harness_config::logging::level_from_env(std::env::var("PLED_LOG").ok().as_deref())
            .unwrap_or_else(pled_harness_config::logging::default_level);
    if let Err(err) =
        pled_harness_config::logging::init_file_logger(&opts.client.paths.client_log(), log_level)
    {
        eprintln!("pled-gui: failed to initialize client logger: {err}");
    }
}

/// Opens the main desktop window, starts the daemon bridge, and runs GPUI on the main thread
/// until the app quits. With [`GuiOptions::remote`] the window drives that host through the relay
/// (a host not paired yet gets the connect dialog first).
pub fn run(mut opts: GuiOptions) -> Result<(), GuiError> {
    check_runtime()?;
    ensure_client_logger(&opts);
    install_panic_hook();

    // The standalone app starts the local daemon it needs (and replaces an outdated idle one);
    // a remote window starts and replaces nothing.
    let local = opts.remote.is_none();
    opts.client.spawn_daemon = local;
    opts.client.replace_outdated_daemon &= local;

    let mut bridge_runtime = match BridgeRuntime::start() {
        Ok(rt) => rt,
        Err(err) => {
            log::error!("failed to start GUI tokio runtime: {err}");
            return Ok(());
        }
    };
    let rt_handle = bridge_runtime.handle().clone();

    {
        // Keep the bridge Tokio runtime context entered on the GPUI main thread across
        // the full app lifetime so every `tokio::spawn`, `spawn_blocking`, and
        // `Handle::try_current()` called by `pled-harness-app` reducers/cache writes lands on
        // the bridge driver thread.
        let _tokio_guard = bridge_runtime.enter();

        // The OS opens `pled://` links in the running app (macOS Apple Events); the callback has
        // no `App`, so the links go through a channel to a task that has one. Awaiting a
        // channel costs nothing at rest.
        let (url_tx, mut url_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<String>>();
        let application = gpui_platform::application();
        application.on_open_urls(move |urls| {
            let _ = url_tx.send(urls);
        });
        application.run(move |cx: &mut App| {
            // Windows: the taskbar and toast identity (AppUserModelID); elsewhere it just
            // names the app for notifications. Before any window opens.
            cx.set_app_identity(crate::window_title::APP_ID, crate::window_title::PRODUCT);
            render_metrics::install(&opts.client.paths.state_dir, cx);

            cx.on_window_closed(|cx, _window_id| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let (url_opts, url_runtime) = (opts.clone(), rt_handle.clone());
            cx.spawn(async move |cx: &mut gpui::AsyncApp| {
                while let Some(urls) = url_rx.recv().await {
                    cx.update(|cx| {
                        crate::remote::open_url::handle(&url_opts, &url_runtime, urls, cx);
                    });
                }
            })
            .detach();

            match unpaired_remote(&opts) {
                Some(error) => crate::remote::dialog::open(opts, rt_handle, error, cx),
                None => open_main_window(opts, rt_handle, cx),
            }
        });
    }

    bridge_runtime.shutdown();
    Ok(())
}

/// For a remote host that has no saved identity yet: why the connect dialog opens (a broken
/// identity file, said in the dialog). `None` when the window can connect right away.
fn unpaired_remote(opts: &GuiOptions) -> Option<Option<String>> {
    let host = opts.remote.as_ref()?;
    match host.is_paired() {
        Ok(true) => None,
        Ok(false) => Some(None),
        Err(error) => Some(Some(t!(
            "shell-remote-pairing-unusable",
            error = error.to_string()
        ))),
    }
}

/// Opens a main window on `opts` (the local daemon, or the remote host it names); the app
/// quits when it cannot.
pub(crate) fn open_main_window(opts: GuiOptions, runtime: Handle, cx: &mut App) {
    let title = match &opts.remote {
        Some(host) => crate::window_title::remote_title(host.name()),
        None => crate::window_title::launch_title(),
    };
    let bounds = Bounds::centered(None, size(px(1400.0), px(1000.0)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            ..Default::default()
        }),
        app_id: Some(crate::window_title::APP_ID.to_owned()),
        ..Default::default()
    };
    let build = |window: &mut gpui::Window, cx: &mut App| {
        cx.new(|cx| HarnessPanel::standalone(opts, runtime, window, cx))
    };
    if cx.has_global::<render_metrics::Metrics>() {
        crate::open_window::open(
            cx,
            options,
            move |window, cx| {
                let panel = build(window, cx);
                cx.new(|_| render_metrics::MeasuredPanel(panel))
            },
            opened,
        )
    } else {
        crate::open_window::open(cx, options, build, opened)
    }
    .detach();
}

fn opened<V: Render + 'static>(result: gpui::Result<gpui::WindowHandle<V>>, cx: &mut App) {
    if let Err(error) = result {
        log::error!("failed to open the main window: {error:#}");
        if cx.windows().is_empty() {
            cx.quit();
        }
    }
}

#[cfg(test)]
#[path = "standalone_tests.rs"]
mod standalone_tests;
