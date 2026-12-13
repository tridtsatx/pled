//! Local and remote desktop launch on the main thread.

use std::path::PathBuf;

use anyhow::Context;
use pled_harness_client::ClientOptions;
use pled_harness_config::Paths;
use pled_harness_gui::GuiOptions;
use pled_harness_i18n::t;
use pled_harness_types::Config;

use super::{
    Cli, Command, build_attach, open_url, override_requests, parse_effort_override,
    parse_mode_override, parse_model_override, remote_ui,
};

#[cfg(any(test, not(any(target_os = "macos", target_os = "windows"))))]
pub fn has_display_env(wayland: Option<&std::ffi::OsStr>, x11: Option<&std::ffi::OsStr>) -> bool {
    wayland.is_some_and(|v| !v.is_empty()) || x11.is_some_and(|v| !v.is_empty())
}

pub(super) fn has_graphical_display() -> bool {
    // A macOS login over SSH has no window-server session.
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

pub(super) fn launch(
    cli: Cli,
    paths: Paths,
    config: Config,
    socket: PathBuf,
    log_level: log::LevelFilter,
) -> anyhow::Result<()> {
    pled_harness_config::logging::init_file_logger(&paths.client_log(), log_level)
        .context(t!("cli-client-logger-failed"))?;
    crate::login_env::log_outcome();
    let options = if let Some(Command::OpenUrl { url }) = cli.command {
        remote_ui::gui_options(open_url::remote_args(&url, &paths)?, paths, config)?
    } else if let Some(name) = cli.remote {
        let args = remote_ui::RemoteArgs {
            name,
            session: cli.session,
            prompt: cli.prompt,
            pair_code: None,
        };
        remote_ui::gui_options(args, paths, config)?
    } else {
        local_options(cli, paths, config, socket)?
    };
    pled_harness_gui::run(options).with_context(|| t!("cli-interactive-desktop-required"))
}

fn local_options(
    args: Cli,
    paths: Paths,
    config: Config,
    socket: PathBuf,
) -> anyhow::Result<GuiOptions> {
    let cwd = std::env::current_dir().context(t!("cli-cwd-failed"))?;
    // Remembered choices (/model, /effort, /mode) win over config defaults;
    // explicit flags win over both.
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
    let mut client = ClientOptions::new(paths, pled_harness_config::APP_VERSION);
    client.socket = Some(socket);
    client.exe = std::env::current_exe().ok();

    Ok(GuiOptions {
        client,
        config,
        attach,
        attach_overrides,
        initial_prompt: args.prompt,
        cwd,
        app_version: pled_harness_config::APP_VERSION.to_string(),
        remote: None,
        pair_code: None,
    })
}

#[cfg(test)]
#[path = "interactive_tests.rs"]
mod interactive_tests;
