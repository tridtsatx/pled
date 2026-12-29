//! pled binary.
//!
//! Desktop GUI and thin CLI wrapper. Backend commands (`serve`, `measurements`,
//! `plugins`, `calibrate`, `import`, `acp`, `shell-worker`) delegate to the
//! sibling `pled-daemon` executable, and `doc-worker` delegates to
//! `pled-doc-worker`.

use std::ffi::OsString;
use std::path::PathBuf;

use clap::Parser;

mod allocator;
mod cli;
mod login_env;

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const DAEMON_BIN_NAME: &str = if cfg!(windows) {
    "pled-daemon.exe"
} else {
    "pled-daemon"
};

const DOC_WORKER_BIN_NAME: &str = if cfg!(windows) {
    "pled-doc-worker.exe"
} else {
    "pled-doc-worker"
};

fn resolve_sibling_exe(bin_name: &str) -> PathBuf {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for candidate_dir in [
            Some(dir),
            dir.parent(),
            dir.ends_with("out")
                .then(|| dir.ancestors().nth(4))
                .flatten(),
        ]
        .into_iter()
        .flatten()
        {
            let candidate = candidate_dir.join(bin_name);
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    PathBuf::from(bin_name)
}

fn exec_sibling(bin_name: &str, raw_args: &[OsString]) -> ! {
    let target = resolve_sibling_exe(bin_name);
    let mut cmd = std::process::Command::new(&target);
    cmd.args(raw_args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = cmd.exec();
        eprintln!("pled: failed to exec {}: {err}", target.display());
        std::process::exit(127);
    }
    #[cfg(not(unix))]
    {
        match cmd.status() {
            Ok(status) => std::process::exit(status.code().unwrap_or(1)),
            Err(err) => {
                eprintln!("pled: failed to run {}: {err}", target.display());
                std::process::exit(127);
            }
        }
    }
}

fn main() {
    let raw_args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let cli = cli::Cli::parse();
    // Delegate backend and worker subcommands immediately, before allocator
    // tuning, login-shell probes, directory creation, config loading, or i18n.
    match &cli.command {
        Some(
            cli::Command::Serve { .. }
            | cli::Command::Measurements
            | cli::Command::Plugins { .. }
            | cli::Command::Calibrate { .. }
            | cli::Command::Import { .. }
            | cli::Command::Acp
            | cli::Command::ShellWorker { .. },
        ) => exec_sibling(DAEMON_BIN_NAME, &raw_args),
        Some(cli::Command::DocWorker) => exec_sibling(DOC_WORKER_BIN_NAME, &raw_args),
        _ => {}
    }

    allocator::init();
    #[cfg(unix)]
    if !matches!(cli.command, Some(cli::Command::OpenUrl { .. }) | None) {
        // SAFETY: resetting SIGPIPE before any thread exists is sound.
        unsafe {
            libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        }
    }
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        pled_harness_update::remove_old(&exe);
        if let Some(dir) = exe.parent() {
            pled_harness_update::remove_old(&dir.join("pled-daemon.exe"));
            pled_harness_update::remove_old(&dir.join("pled-doc-worker.exe"));
        }
        cli::refresh_install_record();
    }
    login_env::apply_at_startup();
    let paths = pled_harness_config::Paths::discover();
    pled_harness_telemetry::install_panic_hook(pled_harness_telemetry::HookEnv {
        config_file: paths.config_file,
        state_dir: paths.state_dir,
        app_version: pled_harness_config::APP_VERSION.to_string(),
    });
    if let Err(err) = cli::main(cli) {
        eprintln!("pled: {err:#}");
        let usage = err.downcast_ref::<pled_harness_remote_client::open_url::OpenUrlError>();
        std::process::exit(if usage.is_some() { 2 } else { 1 });
    }
}
