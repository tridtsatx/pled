//! clap definitions and command dispatch.

use std::io::IsTerminal;

use anyhow::Context;
#[cfg(all(test, feature = "gui"))]
use interactive::has_display_env;
use pled_harness_config::Paths;
use pled_harness_i18n::t;

#[path = "completions_cmd.rs"]
mod completions_cmd;
pub use completions_cmd::ShellArg;
#[path = "daemon.rs"]
mod daemon;
#[path = "doc_cmd.rs"]
mod doc_cmd;
pub use doc_cmd::DocAction;
#[path = "i18n_cmd.rs"]
mod i18n_cmd;
pub use i18n_cmd::I18nAction;
mod console;
#[path = "image_cmd.rs"]
mod image_cmd;
#[cfg(feature = "gui")]
mod interactive;
#[path = "login_cmd.rs"]
mod login_cmd;
mod mcp_bridge;
#[path = "mcp_call.rs"]
mod mcp_call;
#[path = "mcp_cmd.rs"]
mod mcp_cmd;
#[cfg(feature = "gui")]
mod open_url;
#[path = "remote_cmd.rs"]
mod remote_cmd;
#[path = "remote_host_cmd.rs"]
mod remote_host_cmd;
#[path = "remote_host_logic.rs"]
mod remote_host_logic;
#[cfg(feature = "gui")]
mod remote_ui;
#[path = "report_cmd.rs"]
mod report_cmd;
#[path = "run.rs"]
mod run;
#[path = "run_wait.rs"]
mod run_wait;
#[path = "service_cmd.rs"]
mod service_cmd;
#[cfg(not(windows))]
#[path = "service_systemd.rs"]
mod service_systemd;
#[cfg(any(windows, test))]
#[path = "service_task.rs"]
mod service_task;
#[cfg(not(windows))]
#[path = "service_unit.rs"]
mod service_unit;
#[path = "video_cmd.rs"]
mod video_cmd;
pub use service_cmd::ServiceAction;
#[path = "sessions.rs"]
mod sessions;
#[path = "setup_cmd.rs"]
mod setup_cmd;
pub use setup_cmd::SetupAction;
mod stats_cmd;
#[path = "update_cmd.rs"]
mod update_cmd;
#[cfg(windows)]
#[path = "win_integration.rs"]
mod win_integration;
#[cfg(windows)]
pub use win_integration::refresh_install_record;
#[cfg(windows)]
#[path = "win_registry.rs"]
mod win_registry;
#[cfg(windows)]
#[path = "win_shell.rs"]
mod win_shell;
// Pure, so its tests run on every OS; only Windows uses all of it.
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
#[path = "win_values.rs"]
mod win_values;

#[cfg(test)]
#[path = "cli_tests.rs"]
mod cli_tests;

mod args;
mod overrides;
#[cfg(test)]
pub use args::PluginsAction;
pub use args::{
    Cli, Command, DaemonAction, McpAction, RemoteAction, SessionsAction, UpdateChannelArg,
    UpdateVariant,
};
pub use overrides::{
    apply_attach_options, build_attach, override_requests, parse_effort_override,
    parse_mode_override, parse_model_override, parse_profile_override, resolve_attachments,
    resolve_prompt,
};

pub fn main(cli: Cli) -> anyhow::Result<()> {
    // After clap: `--help` and usage errors still reach the console.
    #[cfg(windows)]
    if console::is_windowless_start(&cli, cfg!(feature = "gui")) {
        console::release_if_alone();
    }
    if let Some(Command::McpBridge { ref socket }) = cli.command {
        return mcp_bridge::run(socket);
    }
    // Before the config load below: a broken config must not block an uninstall.
    #[cfg(windows)]
    if let Some(Command::WindowsIntegration { ref action }) = cli.command {
        return win_integration::run(action);
    }
    if let Some(ref dir) = cli.dir {
        let dir_display = dir.display().to_string();
        std::env::set_current_dir(dir)
            .with_context(|| t!("cli-interactive-chdir-failed", dir = dir_display))?;
    }
    if let Some(Command::Doc { action }) = cli.command {
        return doc_cmd::run(action);
    }
    if let Some(Command::Completions { shell }) = cli.command {
        return completions_cmd::run(shell);
    }

    let paths = Paths::discover();
    paths
        .ensure_dirs()
        .with_context(|| t!("cli-dirs-create-failed"))?;
    let config = pled_harness_config::load(&paths).with_context(|| {
        // A bad value or sibling file need not prevent reading ui.language.
        if !matches!(cli.command, Some(Command::Serve { .. })) {
            let table = std::fs::read_to_string(&paths.config_file)
                .ok()
                .and_then(|text| text.parse::<pled_harness_config::toml::Table>().ok());
            let language = table
                .as_ref()
                .and_then(|table| table.get("ui")?.get("language")?.as_str())
                .unwrap_or(pled_harness_i18n::AUTO);
            pled_harness_app::language::apply(&paths, language);
        }
        t!("cli-config-load-failed")
    })?;

    // Every message a person reads from here on comes out in `ui.language`.
    pled_harness_app::language::apply(&paths, &config.ui.language);

    let socket = cli
        .socket
        .clone()
        .or_else(|| config.daemon.socket.clone())
        .unwrap_or_else(|| paths.socket_path());

    let log_level =
        pled_harness_config::logging::level_from_env(std::env::var("PLED_LOG").ok().as_deref())
            .unwrap_or_else(pled_harness_config::logging::default_level);

    anyhow::ensure!(
        cli.remote.is_none() || cli.command.is_none(),
        "{}",
        t!("cli-remote-no-subcommand")
    );

    match cli.command {
        Some(Command::Run {
            prompt,
            session,
            continue_latest,
            json,
            model,
            effort,
            mode,
            dir,
            max_turns,
            max_budget_usd,
            timeout,
            attach: attach_paths,
            output_schema,
            profile,
            freehand,
        }) => {
            if let Some(ref d) = dir {
                let d_display = d.display().to_string();
                std::env::set_current_dir(d)
                    .with_context(|| t!("cli-interactive-chdir-failed", dir = d_display))?;
            }
            if timeout == Some(0) {
                anyhow::bail!("--timeout must be at least 1");
            }
            let parsed_schema = output_schema
                .as_deref()
                .map(run::load_output_schema)
                .transpose()?;
            let files = resolve_attachments(&attach_paths)?;
            pled_harness_config::logging::init_file_logger(&paths.client_log(), log_level)
                .context(t!("cli-client-logger-failed"))?;
            log::info!(
                "pled run starting (version={}, pid={}, log_level={log_level:?})",
                pled_harness_config::APP_VERSION,
                std::process::id()
            );
            let cwd = std::env::current_dir().context(t!("cli-cwd-failed"))?;
            let stdin = std::io::stdin();
            let stdin_is_terminal = stdin.is_terminal();
            let prompt = resolve_prompt(prompt, stdin.lock(), stdin_is_terminal)?;
            let model_route = parse_model_override(model.as_deref(), &config)?;
            let effort_level = parse_effort_override(effort.as_deref())?;
            let mode_val = parse_mode_override(mode.as_deref())?;
            let profile_val = parse_profile_override(profile.as_deref(), freehand)?;
            let mut attach = build_attach(
                session,
                continue_latest,
                cwd,
                model_route.clone(),
                effort_level,
                mode_val,
            );
            apply_attach_options(&mut attach, profile_val, max_turns, max_budget_usd)?;
            let overrides = override_requests(&attach, model_route, effort_level, mode_val);
            let run_opts = run::RunOptions {
                prompt,
                json,
                attach,
                overrides,
                socket: Some(socket),
                paths,
            };
            let extras = run::RunExtras {
                files,
                timeout: timeout.map(std::time::Duration::from_secs),
                output_schema: parsed_schema,
            };
            run::run_with_extras(run_opts, extras)
        }
        Some(Command::Image {
            prompt,
            model,
            size,
            aspect_ratio,
            count,
            reference_images,
            output_path,
            json,
        }) => image_cmd::run(
            image_cmd::ImageArgs {
                prompt,
                model,
                size,
                aspect_ratio,
                count,
                reference_images,
                output_path,
                json,
            },
            Some(socket),
            paths,
        ),
        Some(Command::Video {
            prompt,
            model,
            size,
            aspect_ratio,
            duration_secs,
            reference_images,
            output_path,
            json,
        }) => video_cmd::run(
            video_cmd::VideoArgs {
                prompt,
                model,
                size,
                aspect_ratio,
                duration_secs,
                reference_images,
                output_path,
                json,
            },
            Some(socket),
            paths,
        ),
        Some(Command::Stats { json }) => stats_cmd::run(Some(socket), paths, json),
        Some(Command::Sessions { action }) => {
            pled_harness_config::logging::init_file_logger(&paths.client_log(), log_level)
                .context(t!("cli-client-logger-failed"))?;
            log::info!(
                "pled sessions cli starting (pid={}, log_level={log_level:?})",
                std::process::id()
            );
            sessions::run(action, Some(socket), paths)
        }
        Some(Command::Remote { action }) => remote_host_cmd::run(action, Some(socket), paths),
        Some(Command::Bugreport {
            title,
            description,
            category,
            no_diagnostics,
            dry_run,
            json,
        }) => report_cmd::run_bugreport(
            report_cmd::BugreportArgs {
                title,
                description,
                category: category.into(),
                no_diagnostics,
                dry_run,
                json,
            },
            Some(socket),
            &paths,
            &config,
        ),
        Some(Command::Feedback {
            message,
            category,
            dry_run,
            json,
        }) => report_cmd::run_feedback(
            report_cmd::FeedbackArgs {
                message,
                category: category.into(),
                dry_run,
                json,
            },
            Some(socket),
            &paths,
            &config,
        ),
        Some(Command::Service { action }) => service_cmd::run(action, socket, paths),
        Some(Command::Completions { shell }) => completions_cmd::run(shell),
        Some(Command::I18n { action }) => i18n_cmd::run(action, &config.ui.language, &paths),
        Some(Command::Doc { action }) => doc_cmd::run(action),
        Some(Command::Mcp { action }) => mcp_cmd::run(action, Some(socket), &paths),
        Some(Command::Login { provider, list }) => {
            pled_harness_config::logging::init_file_logger(&paths.client_log(), log_level)
                .context(t!("cli-client-logger-failed"))?;
            log::info!(
                "pled login cli starting (pid={}, log_level={log_level:?})",
                std::process::id()
            );
            login_cmd::run(provider, list, Some(socket), paths)
        }
        Some(Command::Setup {
            action,
            source,
            yes,
        }) => {
            pled_harness_config::logging::init_file_logger(&paths.client_log(), log_level)
                .context(t!("cli-client-logger-failed"))?;
            setup_cmd::run(action, source, yes, socket, paths, &config)
        }
        Some(Command::Update {
            check,
            variant,
            channel,
        }) => update_cmd::run(check, variant, channel, &paths, &config),
        Some(Command::Daemon { action }) => {
            pled_harness_config::logging::init_file_logger(&paths.client_log(), log_level)
                .context(t!("cli-client-logger-failed"))?;
            log::info!(
                "pled daemon cli starting (pid={}, log_level={log_level:?})",
                std::process::id()
            );
            daemon::run(action, socket)
        }
        Some(Command::McpBridge { socket }) => mcp_bridge::run(&socket),
        Some(
            Command::Serve { .. }
            | Command::Measurements
            | Command::Plugins { .. }
            | Command::Calibrate { .. }
            | Command::Import { .. }
            | Command::Acp
            | Command::ShellWorker { .. }
            | Command::DocWorker,
        ) => unreachable!("delegated in main()"),
        #[cfg(windows)]
        Some(Command::WindowsIntegration { action }) => win_integration::run(&action),
        Some(Command::OpenUrl { .. }) | None => {
            #[cfg(feature = "gui")]
            if interactive::has_graphical_display() {
                return interactive::launch(cli, paths, config, socket, log_level);
            }
            // Invalid links remain usage errors even without a desktop.
            if let Some(Command::OpenUrl { url }) = cli.command {
                pled_harness_remote_client::open_url::pairing_code(&url)?;
            }
            anyhow::bail!("{}", t!("cli-interactive-desktop-required"))
        }
    }
}
