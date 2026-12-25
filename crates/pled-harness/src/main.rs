//! pled binary.
//!
//! ```text
//! pled [PROMPT] [-s ID] [--model M] [--effort E] [--mode M] [-C DIR] [--socket P]
//! pled --remote [NAME] [-s ID] [PROMPT]
//! pled serve [--detach] [--socket P]
//! pled run PROMPT [--json] [--model M] [--effort E] [--mode M] [-C DIR]
//! pled sessions [list [--limit N] | delete ID]
//! pled daemon [status | stop [--force]]
//! pled remote pair|devices|revoke DEVICE
//! pled service install|uninstall|status
//! pled setup FILE|URL [--yes]
//! pled setup create [--provider ID]... [--model M] [--effort E] [--with-ui] [--password] [-o FILE]
//! ```
//!
//! - default: load config + prefs, build `GuiOptions` and run the GPUI desktop GUI on the
//!   main thread. A headless start reports the available CLI commands and exits nonzero.
//! - `--remote [NAME]`: open the desktop app on a paired host through the relay instead
//!   of the local daemon. A new host opens the pairing dialog.
//! - `serve`: `--detach` re-executes itself detached (via `pled_harness_client::spawn_daemon`)
//!   and exits; otherwise builds the core and runs the daemon on a multi-thread runtime
//!   with 2 workers; logs to `paths.daemon_log()` (level from `PLED_LOG`).
//! - `run`: headless — connect, attach New, send the prompt, print assistant text to
//!   stdout as it streams (or every event as NDJSON with `--json`), exit after
//!   `TurnEnded`; permission requests are auto-denied unless `--mode bypass|auto`.
//! - `sessions`, `daemon`: thin wrappers over the client.

use clap::Parser;

mod cli;
mod limits;
mod login_env;
#[path = "cli/shell_worker.rs"]
mod shell_worker;

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    let cli = cli::Cli::parse();
    // Workers inherit the task's cwd/environment: no login import, app config, GUI or
    // install maintenance may run before the command.
    if let Some(cli::Command::ShellWorker { command }) = &cli.command {
        shell_worker::run(command);
    }
    if matches!(cli.command, Some(cli::Command::DocWorker)) {
        std::process::exit(pled_harness_docworker::run_stdio_worker());
    }
    // Let `pled sessions list | head` end quietly. The workers above must instead see
    // EPIPE: a builtin writing to a closed pipeline is not the whole process. The daemon
    // (`serve`) and the desktop app keep Rust's default of ignoring SIGPIPE: a closed
    // socket or a document worker that exited early must never kill them. (The worker
    // runner also blocks SIGPIPE on its own writer thread, whatever is set here.)
    #[cfg(unix)]
    if !matches!(
        cli.command,
        Some(cli::Command::Serve { .. } | cli::Command::OpenUrl { .. }) | None
    ) {
        // SAFETY: resetting the SIGPIPE disposition before any thread exists is sound.
        unsafe {
            libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        }
    }
    // Register this binary as the document worker so `read` re-executes `pled doc-worker`.
    if let Ok(exe) = std::env::current_exe() {
        pled_harness_docworker::set_worker_exe(exe.clone());
        // Tasks may run in this binary's embedded shell (`pled shell-worker`) on Windows and Android.
        #[cfg(any(windows, target_os = "android"))]
        pled_harness_exec::shell::set_shell_worker(exe);
    }
    // A Windows update renames the running exe aside instead of replacing it: remove
    // the leftover here, once, before anything else starts. Failed if the old daemon
    // still runs from it; a later start retries.
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        pled_harness_update::remove_old(&exe);
        // An update left the old version in "Installed apps".
        cli::refresh_install_record();
    }
    // First, while the process is still single-threaded: a start from the macOS Dock gets the
    // login shell's environment, and on Windows a daemon started from an old console gets the
    // registry's (PATH with newly installed tools), before anything reads or inherits it.
    login_env::apply_at_startup();
    // Opt-in telemetry's crash record, for every subcommand: where Pled Harness panicked, never
    // what it said, and only while `[telemetry] enabled`.
    let paths = pled_harness_config::Paths::discover();
    pled_harness_telemetry::install_panic_hook(pled_harness_telemetry::HookEnv {
        config_file: paths.config_file,
        state_dir: paths.state_dir,
        app_version: pled_harness_config::APP_VERSION.to_string(),
    });
    if let Err(err) = cli::main(cli) {
        eprintln!("pled: {err:#}");
        // A link that is not ours to open is a usage error, like a bad flag (clap exits 2).
        let usage = err.downcast_ref::<pled_harness_remote_client::open_url::OpenUrlError>();
        std::process::exit(if usage.is_some() { 2 } else { 1 });
    }
}
