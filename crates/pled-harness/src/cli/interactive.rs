//! Interactive launch: shared prep for the desktop GUI (feature `gui`) and the terminal UI.

use std::path::PathBuf;

use anyhow::Context;
use pled_harness_client::ClientOptions;
use pled_harness_config::Paths;
use pled_harness_i18n::t;
use pled_harness_types::{Attach, Config, Request};

use super::{
    build_attach, override_requests, parse_effort_override, parse_mode_override,
    parse_model_override,
};

#[cfg(any(
    test,
    all(feature = "gui", not(any(target_os = "macos", target_os = "windows")))
))]
pub fn has_display_env(wayland: Option<&std::ffi::OsStr>, x11: Option<&std::ffi::OsStr>) -> bool {
    wayland.is_some_and(|v| !v.is_empty()) || x11.is_some_and(|v| !v.is_empty())
}

#[cfg(feature = "gui")]
pub(super) fn has_graphical_display() -> bool {
    // A macOS login over SSH has no window-server session: launching the GUI there fails, so
    // it gets the terminal UI like a Linux box without DISPLAY.
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("SSH_CONNECTION").is_none() && std::env::var_os("SSH_TTY").is_none()
    }
    #[cfg(target_os = "windows")]
    {
        true
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        has_display_env(
            std::env::var_os("WAYLAND_DISPLAY").as_deref(),
            std::env::var_os("DISPLAY").as_deref(),
        )
    }
}

pub(super) struct InteractiveArgs {
    pub(super) prompt: Option<String>,
    pub(super) session: Option<String>,
    pub(super) continue_latest: bool,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    pub(super) mode: Option<String>,
    pub(super) dir: Option<PathBuf>,
    pub(super) socket: Option<PathBuf>,
    pub(super) analyze_mode: bool,
}

pub(super) struct InteractiveLaunch {
    client: ClientOptions,
    config: Config,
    attach: Attach,
    attach_overrides: Vec<Request>,
    initial_prompt: Option<String>,
    cwd: PathBuf,
    app_version: String,
    analyze_mode: bool,
    /// A paired host to drive through the relay instead of the local daemon.
    remote: Option<pled_harness_remote_client::hosts::RemoteHost>,
}

impl InteractiveLaunch {
    /// Drive a paired host through the relay (no local daemon) instead of the socket,
    /// attaching to `attach` on it. Like a remote GUI window, the TUI keeps its state
    /// under the host's own directory (cache, history, images), so two hosts never share
    /// one; the configuration stays this computer's.
    pub(super) fn for_remote(
        mut self,
        host: pled_harness_remote_client::hosts::RemoteHost,
        attach: Attach,
    ) -> Self {
        let paths = host.window_paths(&self.client.paths);
        for dir in [&paths.state_dir, &paths.cache_dir, &paths.data_dir] {
            if let Err(error) = std::fs::create_dir_all(dir) {
                log::warn!("cannot create {}: {error}", dir.display());
            }
        }
        self.client.paths = paths;
        self.remote = Some(host);
        self.attach = attach;
        self
    }
}

pub(super) fn prepare_interactive(
    args: InteractiveArgs,
    paths: Paths,
    config: Config,
    default_socket: PathBuf,
    log_level: log::LevelFilter,
    timing: bool,
    t_start: std::time::Instant,
) -> anyhow::Result<InteractiveLaunch> {
    if let Some(ref dir) = args.dir {
        let dir_display = dir.display().to_string();
        std::env::set_current_dir(dir)
            .with_context(|| t!("cli-interactive-chdir-failed", dir = dir_display))?;
    }
    pled_harness_config::logging::init_file_logger(&paths.client_log(), log_level)
        .context(t!("cli-client-logger-failed"))?;
    crate::login_env::log_outcome();
    log::info!(
        "pled client starting (version={}, pid={}, log_level={log_level:?})",
        pled_harness_config::APP_VERSION,
        std::process::id()
    );
    let cwd = std::env::current_dir().context(t!("cli-cwd-failed"))?;
    // Remembered choices (/model, /effort, /mode) win over config defaults;
    // explicit flags win over both.
    let t = std::time::Instant::now();
    let prefs = pled_harness_config::load_prefs(&paths);
    let flag_model = parse_model_override(args.model.as_deref(), &config)?;
    let flag_effort = parse_effort_override(args.effort.as_deref())?;
    let flag_mode = parse_mode_override(args.mode.as_deref())?;
    let prefs_model = match prefs.model.as_deref() {
        Some(raw) if flag_model.is_none() => match parse_model_override(Some(raw), &config) {
            Ok(route) => route,
            Err(err) if err.to_string().contains("allowed_models") => return Err(err),
            Err(_) => None,
        },
        _ => None,
    };
    let model_route = flag_model.clone().or(prefs_model);
    let attach = build_attach(
        args.session,
        args.continue_latest,
        cwd.clone(),
        model_route,
        flag_effort.or(prefs.effort),
        flag_mode.or(prefs.mode),
    );
    // Only explicit flags re-configure an existing session; prefs are
    // defaults for new sessions and must not rewrite a resumed one.
    let attach_overrides = override_requests(&attach, flag_model, flag_effort, flag_mode);
    pled_harness_tui::timing::mark(timing, "prefs+attach_opts", t);
    pled_harness_tui::timing::mark(timing, "pre_tui_total", t_start);

    let socket = args.socket.unwrap_or(default_socket);
    let mut client = ClientOptions::new(paths, pled_harness_config::APP_VERSION);
    client.socket = Some(socket);
    client.exe = std::env::current_exe().ok();

    Ok(InteractiveLaunch {
        client,
        config,
        attach,
        attach_overrides,
        initial_prompt: args.prompt,
        cwd,
        app_version: pled_harness_config::APP_VERSION.to_string(),
        analyze_mode: args.analyze_mode,
        remote: None,
    })
}

pub(super) fn launch_tui(mut launch: InteractiveLaunch) -> anyhow::Result<()> {
    launch.client.frontend = Some(pled_harness_types::ClientFrontend::Tui);
    // `[ui].color` overrides COLORTERM detection in pled-harness-render.
    if launch.config.ui.color != "auto" && std::env::var_os("PLED_COLOR").is_none() {
        // SAFETY: single-threaded at this point, before the runtime starts.
        unsafe { std::env::set_var("PLED_COLOR", &launch.config.ui.color) };
    }

    let tui_opts = pled_harness_tui::TuiOptions {
        client: launch.client,
        config: launch.config,
        attach: launch.attach,
        attach_overrides: launch.attach_overrides,
        initial_prompt: launch.initial_prompt,
        cwd: launch.cwd,
        app_version: launch.app_version,
        analyze_mode: launch.analyze_mode,
        remote: launch.remote,
    };

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(t!("cli-runtime-create-failed"))?;

    // `None` when the user quit while the background attach was
    // still in flight — no session was ever attached, so there is
    // nothing to resume and no banner to print.
    let session_id = rt
        .block_on(async { pled_harness_tui::run(tui_opts).await })
        .context(t!("cli-tui-failed"))?;

    if let Some(session_id) = session_id {
        println!(
            "{}\n  pled -s {session_id}",
            t!("cli-interactive-resume-hint")
        );
    }

    Ok(())
}

/// The front end for a bare `pled`: the GUI when this build has one and a window system is
/// reachable, the terminal UI otherwise.
#[cfg(feature = "gui")]
pub(super) fn launch_default(launch: InteractiveLaunch) -> anyhow::Result<()> {
    if has_graphical_display() {
        // A desktop without the window libraries (xkbcommon, libxcb, libwayland-client)
        // still gets a working front end.
        match pled_harness_gui::check_runtime() {
            Ok(()) => launch_gui(launch),
            Err(error) => {
                eprintln!(
                    "{}",
                    t!("cli-interactive-gui-fallback", error = error.to_string())
                );
                launch_tui(launch)
            }
        }
    } else {
        eprintln!("{}", t!("cli-interactive-no-display-fallback"));
        launch_tui(launch)
    }
}

/// Built without the `gui` feature (static musl builds cannot load the window libraries):
/// there is only the terminal UI.
#[cfg(not(feature = "gui"))]
pub(super) fn launch_default(launch: InteractiveLaunch) -> anyhow::Result<()> {
    launch_tui(launch)
}

#[cfg(feature = "gui")]
fn launch_gui(launch: InteractiveLaunch) -> anyhow::Result<()> {
    let gui_opts = pled_harness_gui::GuiOptions {
        client: launch.client,
        config: launch.config,
        attach: launch.attach,
        attach_overrides: launch.attach_overrides,
        initial_prompt: launch.initial_prompt,
        cwd: launch.cwd,
        app_version: launch.app_version,
        remote: launch.remote,
        pair_code: None,
    };
    pled_harness_gui::run(gui_opts)?;
    Ok(())
}

#[cfg(test)]
#[path = "interactive_tests.rs"]
mod interactive_tests;
