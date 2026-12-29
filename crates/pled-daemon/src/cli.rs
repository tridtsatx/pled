//! CLI definitions and dispatch for `pled-daemon` (plain English errors, no GUI/i18n).

use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand, ValueHint};
#[cfg(feature = "acp")]
use pled_harness_client::ClientOptions;
use pled_harness_config::Paths;

use crate::{calibrate_cmd, import_cmd, plugins_cmd, serve};

#[derive(Parser, Debug)]
#[command(
    name = "pled-daemon",
    version = pled_harness_config::DISPLAY_VERSION,
    about = "Pled Harness background daemon and headless backend workers",
)]
pub struct Cli {
    /// Working directory.
    #[arg(short = 'C', long, value_name = "DIR", value_hint = ValueHint::DirPath)]
    pub dir: Option<PathBuf>,

    /// Path to the daemon Unix domain socket.
    #[arg(long, value_name = "PATH", value_hint = ValueHint::FilePath)]
    pub socket: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Start the background daemon server to manage sessions and agents.
    Serve {
        #[arg(long)]
        detach: bool,
        #[arg(long, value_name = "PATH", value_hint = ValueHint::FilePath)]
        socket: Option<PathBuf>,
        #[arg(long = "local-listen", env = "PLED_LOCAL_LISTEN", value_name = "ADDR")]
        local_listen: Option<String>,
        #[arg(long = "embedded-shell", env = "PLED_EMBEDDED_SHELL")]
        embedded_shell: bool,
    },
    /// Export recorded measurement rows as JSONL.
    #[command(hide = true)]
    Measurements,
    /// Manage plugins.
    Plugins {
        #[command(subcommand)]
        action: Option<PluginsAction>,
    },
    /// Import MCP servers and skills from other coding agents.
    Import {
        #[arg(long = "from", value_name = "SOURCE")]
        from: Vec<String>,
        #[arg(long)]
        mcp: bool,
        #[arg(long)]
        skills: bool,
        #[arg(long)]
        apply: bool,
        #[arg(long)]
        force: bool,
    },
    /// Measure a model route's prompt cache and long-context quality.
    #[command(hide = true)]
    Calibrate {
        route: String,
        #[arg(long)]
        ttl: bool,
        #[arg(long)]
        quality: bool,
        #[arg(long, value_name = "DIR", value_hint = ValueHint::DirPath)]
        out: Option<PathBuf>,
        #[arg(long, value_name = "TOKENS", default_value_t = 64_000)]
        tokens: u32,
        #[arg(long, value_name = "TOKENS")]
        window: Option<u32>,
        #[arg(long, value_name = "N", default_value_t = 3)]
        seeds: u32,
        #[arg(long, value_name = "TOKENS", default_value_t = 16)]
        max_output: u32,
    },
    /// Run as an ACP (Agent Client Protocol) agent over stdio.
    #[cfg(feature = "acp")]
    Acp,
    /// Run one command in the embedded shell.
    #[command(hide = true, name = "shell-worker")]
    ShellWorker {
        #[arg(short = 'c', value_name = "COMMAND", allow_hyphen_values = true)]
        command: String,
    },
}

#[derive(Subcommand, Debug, PartialEq)]
pub enum PluginsAction {
    List,
    Check {
        #[arg(value_name = "DIR", value_hint = ValueHint::DirPath)]
        dir: Option<PathBuf>,
    },
}

pub fn main(cli: Cli) -> anyhow::Result<()> {
    if let Some(ref dir) = cli.dir {
        std::env::set_current_dir(dir)
            .with_context(|| format!("failed to change directory to {}", dir.display()))?;
    }
    if let Command::Plugins {
        action: Some(PluginsAction::Check { ref dir }),
    } = cli.command
    {
        return plugins_cmd::run_check(dir.as_deref());
    }

    let paths = Paths::discover();
    paths
        .ensure_dirs()
        .context("failed to create pled directories")?;
    let config = pled_harness_config::load(&paths).context("failed to load configuration")?;
    let socket = cli
        .socket
        .clone()
        .or_else(|| config.daemon.socket.clone())
        .unwrap_or_else(|| paths.socket_path());
    let log_level =
        pled_harness_config::logging::level_from_env(std::env::var("PLED_LOG").ok().as_deref())
            .unwrap_or_else(pled_harness_config::logging::default_level);

    match cli.command {
        Command::Serve {
            detach,
            socket: serve_socket,
            local_listen,
            embedded_shell,
        } => {
            let socket = serve_socket
                .or(cli.socket)
                .or_else(|| config.daemon.socket.clone())
                .unwrap_or_else(|| paths.socket_path());
            serve::run(
                serve::ServeArgs {
                    detach,
                    socket,
                    local_listen,
                    embedded_shell,
                },
                paths,
                config,
                log_level,
            )
        }
        Command::Measurements => {
            pled_harness_store::measurements::export(&paths.db_file(), std::io::stdout().lock())?;
            Ok(())
        }
        Command::Plugins { action } => plugins_cmd::run(action, &config),
        Command::Import {
            from,
            mcp,
            skills,
            apply,
            force,
        } => import_cmd::run(
            import_cmd::ImportArgs {
                from,
                mcp,
                skills,
                apply,
                force,
            },
            &paths,
        ),
        Command::Calibrate {
            route,
            ttl,
            quality,
            out,
            tokens,
            window,
            seeds,
            max_output,
        } => calibrate_cmd::run(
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
        #[cfg(feature = "acp")]
        Command::Acp => {
            pled_harness_config::logging::init_file_logger(&paths.acp_log(), log_level)
                .context("failed to initialize ACP logger")?;
            let mut client_opts =
                ClientOptions::new(paths.clone(), pled_harness_config::APP_VERSION);
            client_opts.socket = Some(socket);
            client_opts.frontend = Some(pled_harness_types::ClientFrontend::Acp);
            pled_harness_acp::run(client_opts, config).context("ACP agent failed")
        }
        Command::ShellWorker { command } => crate::shell_worker::run(&command),
    }
}
