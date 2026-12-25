//! `pled serve`: run the daemon in foreground or detached.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use pled_harness_config::Paths;
use pled_harness_daemon::DaemonOptions;
use pled_harness_i18n::t;
use pled_harness_types::Config;

pub struct ServeArgs {
    pub detach: bool,
    pub socket: PathBuf,
    pub local_listen: Option<String>,
    pub embedded_shell: bool,
}

pub fn run(
    args: ServeArgs,
    paths: Paths,
    mut config: Config,
    log_level: log::LevelFilter,
) -> anyhow::Result<()> {
    let ServeArgs {
        detach,
        socket,
        local_listen,
        embedded_shell,
    } = args;
    if let Some(ref addr) = local_listen {
        pled_harness_types::validate_local_listen(addr)
            .map_err(|reason| anyhow::anyhow!("invalid --local-listen {addr:?}: {reason}"))?;
        config.remote.local_listen = Some(addr.clone());
    }
    if detach {
        let exe = std::env::current_exe().context(t!("cli-serve-exe-failed"))?;
        let mut extra = Vec::new();
        if let Some(addr) = local_listen {
            extra.push("--local-listen".to_string());
            extra.push(addr);
        }
        if embedded_shell {
            extra.push("--embedded-shell".to_string());
        }
        let pid =
            pled_harness_client::spawn_daemon(&exe, &socket, &paths.daemon_log(), &extra, None)
                .with_context(|| t!("cli-serve-spawn-failed"))?;
        println!("{pid}");
        return Ok(());
    }

    if embedded_shell {
        pled_harness_exec::shell::set_force_embedded_shell(true);
    }

    // The daemon re-executes the `pled` binary; rename the process so it
    // shows up as `pled-daemon` (15-byte comm limit) in top/btop.
    #[cfg(target_os = "linux")]
    // SAFETY: PR_SET_NAME copies a NUL-terminated name out of our address
    // space and writes only this task's comm; the literal is NUL-terminated.
    unsafe {
        libc::prctl(libc::PR_SET_NAME, c"pled-daemon".as_ptr(), 0, 0, 0);
    }

    let log_level =
        pled_harness_config::logging::level_from_env(std::env::var("PLED_LOG").ok().as_deref())
            .unwrap_or_else(|| {
                if log_level == log::LevelFilter::Info {
                    pled_harness_config::logging::default_level()
                } else {
                    log_level
                }
            });

    pled_harness_config::logging::init_file_logger(&paths.daemon_log(), log_level)
        .context(t!("cli-daemon-logger-failed"))?;
    crate::login_env::log_outcome();
    log::info!(
        "pled daemon starting (version={}, pid={}, log_level={log_level:?})",
        pled_harness_config::APP_VERSION,
        std::process::id()
    );

    // Before the runtime and any fd-holding state exist: 256 agents need far more fds
    // than a typical default soft limit allows.
    let (nofile_old, nofile_new) = crate::limits::raise_nofile();
    log::info!("nofile soft {nofile_old} -> {nofile_new}");

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .context(t!("cli-runtime-create-failed"))?;

    rt.block_on(async move {
        // Before anything touches the store or the socket; held until the daemon is gone.
        paths
            .ensure_dirs()
            .context(t!("cli-serve-daemon-build-failed"))?;
        let _instance = pled_harness_daemon::InstanceLock::acquire(&paths.lock_file(), &socket)
            .context(t!("cli-serve-daemon-run-failed"))?;
        let daemon_opts = DaemonOptions {
            paths: paths.clone(),
            config: Arc::new(config),
            socket,
            app_version: pled_harness_config::APP_VERSION.to_string(),
        };
        let core = pled_harness_daemon::build_core(&daemon_opts)
            .await
            .context(t!("cli-serve-daemon-build-failed"))?;
        pled_harness_daemon::run(daemon_opts, core)
            .await
            .context(t!("cli-serve-daemon-run-failed"))?;
        Ok::<(), anyhow::Error>(())
    })?;

    Ok(())
}
