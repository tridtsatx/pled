//! clap definitions and command dispatch.

use std::io::IsTerminal;

use anyhow::Context;
#[cfg(test)]
use interactive::has_display_env;
use interactive::{InteractiveArgs, launch_default, launch_tui, prepare_interactive};
use pled_harness_client::ClientOptions;
use pled_harness_config::Paths;
use pled_harness_i18n::t;

#[path = "daemon.rs"]
mod daemon;
#[path = "i18n_cmd.rs"]
mod i18n_cmd;
pub use i18n_cmd::I18nAction;
mod calibrate_cmd;
mod console;
#[path = "import_cmd.rs"]
mod import_cmd;
mod interactive;
#[path = "login_cmd.rs"]
mod login_cmd;
mod mcp_bridge;
#[path = "mcp_call.rs"]
mod mcp_call;
#[path = "mcp_cmd.rs"]
mod mcp_cmd;
#[path = "memory_cmd.rs"]
mod memory_cmd;
mod open_url;
#[path = "plugins_cmd.rs"]
mod plugins_cmd;
#[path = "remote_cmd.rs"]
mod remote_cmd;
#[path = "remote_host_cmd.rs"]
mod remote_host_cmd;
#[path = "remote_host_logic.rs"]
mod remote_host_logic;
mod remote_ui;
#[path = "run.rs"]
mod run;
#[path = "run_wait.rs"]
mod run_wait;
mod sandbox_bridge;
#[path = "serve.rs"]
mod serve;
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
pub use args::{
    Cli, Command, DaemonAction, McpAction, PluginsAction, RemoteAction, SessionsAction,
    UpdateVariant,
};
pub use overrides::{
    build_attach, override_requests, parse_effort_override, parse_mode_override,
    parse_model_override, resolve_prompt,
};

#[cfg(windows)]
fn show_sandbox(config: &pled_harness_sandbox::SandboxConfig, paths: &Paths) -> anyhow::Result<()> {
    use pled_harness_sandbox as sandbox;

    let cwd = std::env::current_dir().context(t!("cli-cwd-failed"))?;
    let consent_file = paths.sandbox_consent_file();
    let consent = sandbox::ConsentStore::load(&consent_file)?;
    // Match SandboxCtl's profile rules without creating or sweeping session directories.
    let env = sandbox::ResolveEnv {
        own_secret_files: vec![paths.providers_file(), paths.auth_file()],
        own_protected_files: vec![paths.config_file(), consent_file],
        own_read_dirs: vec![paths.spool_dir(), paths.tool_output_dir()],
        ..sandbox::ResolveEnv::from_process()?
    };
    let resolved = sandbox::resolve_policy(&sandbox::ResolveRequest {
        config,
        project_root: &cwd,
        consent: &consent,
        env: &env,
        tmp_dir: &sandbox::private_tmp_path(&paths.sandbox_tmp_base(), "preview"),
    })?;
    let os = resolved
        .policy
        .is_enforced()
        .then(sandbox::probe_os_sandbox);
    let status = sandbox::sandbox_status(&resolved, os.as_ref());
    for line in pled_harness_app::sandbox_view::status_lines(&status) {
        println!("{line}");
    }
    Ok(())
}

pub fn main(mut cli: Cli) -> anyhow::Result<()> {
    // After clap: `--help` and usage errors still reach the console.
    #[cfg(windows)]
    if console::is_windowless_start(&cli, cfg!(feature = "gui")) {
        console::release_if_alone();
    }
    if let Some(Command::McpBridge { ref socket }) = cli.command {
        return mcp_bridge::run(socket);
    }
    if let Some(Command::SandboxBridge {
        ref socket,
        port,
        ref command,
    }) = cli.command
    {
        std::process::exit(sandbox_bridge::run(socket, port, command));
    }
    // Before the config load below: a broken config must not block an uninstall.
    #[cfg(windows)]
    if let Some(Command::WindowsIntegration { ref action }) = cli.command {
        return win_integration::run(action);
    }
    let timing = pled_harness_tui::timing::enabled();
    let t_start = std::time::Instant::now();

    if let Some(ref dir) = cli.dir {
        let dir_display = dir.display();
        std::env::set_current_dir(dir)
            .with_context(|| format!("failed to change directory to {dir_display}"))?;
    }

    let t = std::time::Instant::now();
    let paths = Paths::discover();
    // A session command has its endpoint already. Its sandbox need not even
    // show the daemon's profile, much less allow mkdir/chmod there.
    if cli.remote.is_none()
        && let Some(Command::Mcp { action }) = &mut cli.command
        && mcp_call::is_session_action(action.as_ref())
    {
        pled_harness_i18n::set_language(&std::env::var("PLED_LANGUAGE").unwrap_or_default());
        return mcp_cmd::run(action.take(), &paths);
    }
    paths.ensure_dirs().context(t!("cli-dirs-create-failed"))?;
    pled_harness_tui::timing::mark(timing, "paths_discover+dirs", t);

    let t = std::time::Instant::now();
    let config = pled_harness_config::load(&paths).with_context(|| {
        // A bad value or sibling file need not prevent reading ui.language.
        let table = std::fs::read_to_string(&paths.config_file)
            .ok()
            .and_then(|text| text.parse::<pled_harness_config::toml::Table>().ok());
        let language = table
            .as_ref()
            .and_then(|table| table.get("ui")?.get("language")?.as_str())
            .unwrap_or(pled_harness_i18n::AUTO);
        pled_harness_app::language::apply(&paths, language);
        t!("cli-config-load-failed")
    })?;
    pled_harness_tui::timing::mark(timing, "config_load", t);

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

    if let Some(name) = cli.remote {
        anyhow::ensure!(cli.command.is_none(), "{}", t!("cli-remote-no-subcommand"));
        let args = remote_ui::RemoteArgs {
            name,
            session: cli.session,
            prompt: cli.prompt,
            force_tui: false,
            pair_code: None,
        };
        return remote_ui::run(args, paths, config, log_level, timing, t_start);
    }

    match cli.command {
        Some(Command::Serve {
            detach,
            socket: serve_socket,
        }) => {
            let socket = serve_socket
                .or(cli.socket)
                .or_else(|| config.daemon.socket.clone())
                .unwrap_or_else(|| paths.socket_path());
            serve::run(detach, socket, paths, config, log_level)
        }
        Some(Command::Run {
            prompt,
            session,
            continue_latest,
            json,
            model,
            effort,
            mode,
            dir,
        }) => {
            if let Some(ref d) = dir {
                let d_display = d.display().to_string();
                std::env::set_current_dir(d)
                    .with_context(|| t!("cli-interactive-chdir-failed", dir = d_display))?;
            }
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
            let attach = build_attach(
                session,
                continue_latest,
                cwd,
                model_route.clone(),
                effort_level,
                mode_val,
            );
            let overrides = override_requests(&attach, model_route, effort_level, mode_val);
            let run_opts = run::RunOptions {
                prompt,
                json,
                attach,
                overrides,
                socket: Some(socket),
                paths,
            };
            run::run(run_opts)
        }
        Some(Command::Measurements) => {
            pled_harness_store::measurements::export(&paths.db_file(), std::io::stdout().lock())?;
            Ok(())
        }
        Some(Command::Stats { json }) => stats_cmd::run(Some(socket), paths, json),
        #[cfg(windows)]
        Some(Command::Sandbox {
            action: None | Some(args::SandboxAction::Status | args::SandboxAction::Explain),
        }) => show_sandbox(&config.sandbox, &paths),
        Some(Command::Calibrate {
            route,
            ttl,
            quality,
            out,
            tokens,
            window,
            seeds,
            max_output,
        }) => calibrate_cmd::run(
            calibrate_cmd::CalibrateArgs {
                route,
                ttl,
                quality,
                out,
                tokens,
                window,
                seeds,
                max_output,
            },
            &paths,
            &config,
        ),
        Some(Command::Sessions { action }) => {
            pled_harness_config::logging::init_file_logger(&paths.client_log(), log_level)
                .context(t!("cli-client-logger-failed"))?;
            log::info!(
                "pled sessions cli starting (pid={}, log_level={log_level:?})",
                std::process::id()
            );
            sessions::run(action, Some(socket), paths)
        }
        Some(Command::OpenUrl { url }) => {
            let args = open_url::remote_args(&url, &paths)?;
            remote_ui::run(args, paths, config, log_level, timing, t_start)
        }
        Some(Command::Remote { action }) => remote_host_cmd::run(action, Some(socket), paths),
        Some(Command::Service { action }) => service_cmd::run(action, socket, paths),
        Some(Command::I18n { action }) => i18n_cmd::run(action, &config.ui.language, &paths),
        Some(Command::Mcp { action }) => mcp_cmd::run(action, &paths),
        Some(Command::Memory { action }) => memory_cmd::run(action, &config, &paths),
        Some(Command::Plugins { action }) => plugins_cmd::run(action, &config),
        Some(Command::Import {
            from,
            mcp,
            skills,
            apply,
            force,
        }) => {
            let args = import_cmd::ImportArgs {
                from,
                mcp,
                skills,
                apply,
                force,
            };
            import_cmd::run(args, &paths)
        }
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
        Some(Command::Update { check, variant }) => update_cmd::run(check, variant, &config),
        Some(Command::Daemon { action }) => {
            pled_harness_config::logging::init_file_logger(&paths.client_log(), log_level)
                .context(t!("cli-client-logger-failed"))?;
            log::info!(
                "pled daemon cli starting (pid={}, log_level={log_level:?})",
                std::process::id()
            );
            daemon::run(action, socket)
        }
        #[cfg(feature = "acp")]
        Some(Command::Acp) => {
            pled_harness_config::logging::init_file_logger(&paths.acp_log(), log_level)
                .context(t!("cli-client-logger-failed"))?;
            let mut client_opts =
                ClientOptions::new(paths.clone(), pled_harness_config::APP_VERSION);
            client_opts.socket = Some(socket);
            client_opts.frontend = Some(pled_harness_types::ClientFrontend::Acp);
            pled_harness_acp::run(client_opts, config).context("ACP agent failed")
        }
        Some(Command::McpBridge { socket }) => mcp_bridge::run(&socket),
        // Exited above, before the config loads: a sandbox init must start instantly.
        Some(Command::SandboxBridge { .. }) => Ok(()),
        Some(Command::ShellWorker { command }) => crate::shell_worker::run(&command),
        #[cfg(windows)]
        Some(Command::WindowsIntegration { action }) => win_integration::run(&action),
        Some(Command::Tui {
            prompt,
            session,
            continue_latest,
            model,
            effort,
            mode,
            dir,
            socket: tui_socket,
            analyze_mode,
            remote,
        }) => {
            if let Some(name) = remote {
                let args = remote_ui::RemoteArgs {
                    name,
                    session: session.or(cli.session),
                    prompt: prompt.or(cli.prompt),
                    force_tui: true,
                    pair_code: None,
                };
                return remote_ui::run(args, paths, config, log_level, timing, t_start);
            }
            let launch = prepare_interactive(
                InteractiveArgs {
                    prompt: prompt.or(cli.prompt),
                    session: session.or(cli.session),
                    continue_latest: continue_latest || cli.continue_latest,
                    model: model.or(cli.model),
                    effort: effort.or(cli.effort),
                    mode: mode.or(cli.mode),
                    dir,
                    socket: tui_socket,
                    analyze_mode: analyze_mode || cli.analyze_mode,
                },
                paths,
                config,
                socket,
                log_level,
                timing,
                t_start,
            )?;
            launch_tui(launch)
        }
        None => {
            let launch = prepare_interactive(
                InteractiveArgs {
                    prompt: cli.prompt,
                    session: cli.session,
                    continue_latest: cli.continue_latest,
                    model: cli.model,
                    effort: cli.effort,
                    mode: cli.mode,
                    dir: None,
                    socket: None,
                    analyze_mode: cli.analyze_mode,
                },
                paths,
                config,
                socket,
                log_level,
                timing,
                t_start,
            )?;
            launch_default(launch)
        }
    }
}
