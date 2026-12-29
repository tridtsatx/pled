//! The `pled` desktop app: its own window, runtime, logger and panic hook around one
//! [`HarnessPanel`](crate::embed::HarnessPanel). Everything here is what an embedding host does
//! for itself, which is why this module (and the platform backends it needs) is the
//! `standalone` feature.

use std::backtrace::Backtrace;
use std::cell::{Cell, RefCell};
use std::panic::PanicHookInfo;
use std::rc::Rc;
use std::sync::Once;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};

use pled_harness_i18n::t;
use tokio::runtime::Handle;

use crate::GuiOptions;
use crate::app::{BridgeRuntime, GuiAppError};
use crate::embed::HarnessPanel;

#[path = "render_metrics.rs"]
mod render_metrics;

/// Why the desktop GUI could not start.
#[derive(Debug, thiserror::Error)]
pub enum GuiError {
    /// A system library the window needs is missing. Headless commands do not need it.
    #[error("{}", t!("shell-gui-display-libraries", error = .0))]
    DisplayLibraries(String),
    #[error(transparent)]
    App(#[from] GuiAppError),
    #[error("{0}")]
    DisplayConnection(String),
}

struct Startup {
    error: Rc<RefCell<Option<GuiError>>>,
    window_opened: bool,
}

impl gpui::Global for Startup {}

/// Checks that the system libraries the window needs (xkbcommon, and libxcb on X11) can be
/// loaded before creating the desktop application.
fn check_runtime() -> Result<(), GuiError> {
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

thread_local! {
    // GPUI can only open an inherited Wayland socket during startup, where it panics on failure.
    static CONNECTING_DISPLAY: Cell<bool> = const { Cell::new(false) };
}

fn install_panic_hook() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let report = format_panic_report(info);
            log::error!(target: "pled_harness_gui::panic", "{report}");
            log::logger().flush();
            if CONNECTING_DISPLAY.get() {
                eprintln!("pled: {}", t!("cli-interactive-desktop-required"));
            } else {
                eprintln!("{report}");
            }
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

    // GPUI consumes startup environment variables before the bridge thread starts.
    #[cfg(target_os = "linux")]
    let connect_display = std::env::var_os("WAYLAND_SOCKET").is_none_or(|socket| socket.is_empty());
    #[cfg(target_os = "linux")]
    let environment = {
        let mut environment = gpui::GraphicalEnvironment::detect();
        environment.activation_token = std::env::var("XDG_ACTIVATION_TOKEN").ok();
        #[cfg(feature = "webview")]
        if environment
            .x11_display
            .as_ref()
            .is_some_and(|v| !v.is_empty())
            && std::env::var_os("PLED_WEBVIEW_WAYLAND").is_none()
        {
            gtk::gdk::set_allowed_backends("x11");
            if gtk::init().is_ok() {
                environment.wayland_display = None;
            } else {
                log::warn!("gtk init failed; live webview disabled");
            }
        }
        environment
    };
    CONNECTING_DISPLAY.set(true);
    let application = gpui_platform::application();
    CONNECTING_DISPLAY.set(false);

    let mut bridge_runtime = BridgeRuntime::start()?;
    let rt_handle = bridge_runtime.handle().clone();
    let startup_error = Rc::new(RefCell::new(None));
    let startup = Startup {
        error: startup_error.clone(),
        window_opened: false,
    };

    {
        // Keep the bridge Tokio runtime context entered on the GPUI main thread across
        // the full app lifetime so every `tokio::spawn`, `spawn_blocking`, and
        // `Handle::try_current()` called by `pled-harness-app` reducers/cache writes lands on
        // the bridge driver thread.
        let _tokio_guard = bridge_runtime.enter();

        // The OS opens `pled://` links in the running app (macOS Apple Events); the callback has
        // no `App`, so the links go through a channel to a task that has one. Awaiting a
        // channel costs nothing at rest.
        let (url_tx, url_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<String>>();
        // Inherited Wayland sockets are only supported by GPUI's initial connection path.
        #[cfg(target_os = "linux")]
        let application = if connect_display {
            application.with_windowing(gpui::WindowingRequest::Headless)
        } else {
            application
        };
        application.on_open_urls(move |urls| {
            let _ = url_tx.send(urls);
        });
        CONNECTING_DISPLAY.set(true);
        application.run(move |cx: &mut App| {
            CONNECTING_DISPLAY.set(false);
            cx.set_global(startup);
            #[cfg(target_os = "linux")]
            if connect_display {
                let connecting =
                    cx.request_windowing(gpui::WindowingRequest::Windowed(environment));
                cx.spawn(
                    async move |cx: &mut gpui::AsyncApp| match connecting.await {
                        Ok(()) => cx.update(|cx| launch(opts, rt_handle, url_rx, cx)),
                        Err(error) => cx.update(|cx| {
                            fail_startup(GuiError::DisplayConnection(format!("{error:#}")), cx);
                        }),
                    },
                )
                .detach();
            } else {
                launch(opts, rt_handle, url_rx, cx);
            }
            #[cfg(not(target_os = "linux"))]
            launch(opts, rt_handle, url_rx, cx);
        });
    }

    bridge_runtime.shutdown();
    let error = startup_error.borrow_mut().take();
    error.map_or(Ok(()), Err)
}

fn launch(
    opts: GuiOptions,
    runtime: Handle,
    mut url_rx: tokio::sync::mpsc::UnboundedReceiver<Vec<String>>,
    cx: &mut App,
) {
    // Set the taskbar and notification identity before opening any window.
    cx.set_app_identity(crate::window_title::APP_ID, crate::window_title::PRODUCT);
    crate::notifications::install_response_handler(cx);
    render_metrics::install(&opts.client.paths.state_dir, cx);
    cx.on_window_closed(|cx, _window_id| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();

    let (url_opts, url_runtime) = (opts.clone(), runtime.clone());
    cx.spawn(async move |cx: &mut gpui::AsyncApp| {
        while let Some(urls) = url_rx.recv().await {
            cx.update(|cx| {
                crate::remote::open_url::handle(&url_opts, &url_runtime, urls, cx);
            });
        }
    })
    .detach();

    match unpaired_remote(&opts) {
        Some(error) => crate::remote::dialog::open(opts, runtime, error, cx),
        None => open_main_window(opts, runtime, cx),
    }
}

fn fail_startup(error: GuiError, cx: &mut App) {
    log::error!("{error}");
    if let Some(startup) = cx.try_global::<Startup>()
        && !startup.window_opened
    {
        *startup.error.borrow_mut() = Some(error);
    }
    if cx.windows().is_empty() {
        cx.quit();
    }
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

/// Opens a main window attached to `session`, preserving `template.remote` so remote windows
/// open against the same paired host.
pub(crate) fn open_session_window(
    mut template: GuiOptions,
    runtime: Handle,
    session: pled_harness_types::SessionId,
    cx: &mut App,
) {
    template.attach = pled_harness_types::Attach::Resume { session };
    template.attach_overrides.clear();
    template.initial_prompt = None;
    template.pair_code = None;
    if template.remote.is_some() {
        template.client.spawn_daemon = false;
        template.client.replace_outdated_daemon = false;
    }
    open_main_window(template, runtime, cx);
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

pub(crate) fn opened<V: Render + 'static>(
    result: gpui::Result<gpui::WindowHandle<V>>,
    cx: &mut App,
) {
    match result {
        Ok(_) => {
            if cx.has_global::<Startup>() {
                cx.global_mut::<Startup>().window_opened = true;
            }
        }
        Err(error) => fail_startup(GuiAppError::WindowOpen(format!("{error:#}")).into(), cx),
    }
}

#[cfg(test)]
#[path = "standalone_tests.rs"]
mod standalone_tests;
