//! `pled-daemon`: headless daemon and backend CLI workers.

use clap::Parser;

mod allocator;
mod calibrate_cmd;
mod cli;
mod import_cmd;
mod limits;
mod login_env;
mod plugins_cmd;
mod serve;
mod shell_worker;

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    allocator::init();
    let cli = cli::Cli::parse();
    // Workers inherit the task's cwd/environment: no login import or config load first.
    if let cli::Command::ShellWorker { command } = &cli.command {
        shell_worker::run(command);
    }
    #[cfg(unix)]
    if !matches!(cli.command, cli::Command::Serve { .. }) {
        // SAFETY: resetting SIGPIPE before spawning threads is sound.
        unsafe {
            libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        }
    }
    #[cfg(any(windows, target_os = "android"))]
    if let Ok(exe) = std::env::current_exe() {
        pled_harness_exec::shell::set_shell_worker(exe);
    }
    login_env::apply_at_startup();
    let paths = pled_harness_config::Paths::discover();
    pled_harness_telemetry::install_panic_hook(pled_harness_telemetry::HookEnv {
        config_file: paths.config_file,
        state_dir: paths.state_dir,
        app_version: pled_harness_config::APP_VERSION.to_string(),
    });
    if let Err(err) = cli::main(cli) {
        eprintln!("pled-daemon: {err:#}");
        std::process::exit(1);
    }
}
