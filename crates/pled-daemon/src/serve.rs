//! `pled-daemon serve`: run the daemon in foreground or detached (no i18n overhead).

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use pled_harness_config::Paths;
use pled_harness_daemon::DaemonOptions;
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
        let exe = std::env::current_exe().context("failed to resolve pled-daemon executable")?;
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
                .context("failed to spawn detached daemon")?;
        println!("{pid}");
        return Ok(());
    }

    if embedded_shell {
        pled_harness_exec::shell::set_force_embedded_shell(true);
    }

    #[cfg(target_os = "linux")]
    // SAFETY: PR_SET_NAME copies a NUL-terminated literal into this task's comm.
    unsafe {
        libc::prctl(libc::PR_SET_NAME, c"pled-daemon".as_ptr(), 0, 0, 0);
    }

    #[cfg(all(target_os = "linux", target_env = "gnu", not(feature = "mimalloc")))]
    // SAFETY: called before spawning worker threads on non-mimalloc builds.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 4);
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
        .context("failed to initialize daemon logger")?;
    crate::login_env::log_outcome();
    log::info!(
        "pled daemon starting (version={}, pid={}, log_level={log_level:?})",
        pled_harness_config::APP_VERSION,
        std::process::id()
    );

    let (nofile_old, nofile_new) = crate::limits::raise_nofile();
    log::info!("nofile soft {nofile_old} -> {nofile_new}");

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(16)
        .thread_keep_alive(std::time::Duration::from_secs(5))
        .enable_all()
        .build()
        .context("failed to create tokio runtime")?;

    rt.block_on(async move {
        paths
            .ensure_dirs()
            .context("failed to initialize daemon directories")?;
        let _instance = pled_harness_daemon::InstanceLock::acquire(&paths.lock_file(), &socket)
            .context("failed to acquire daemon instance lock")?;
        let daemon_opts = DaemonOptions {
            paths: paths.clone(),
            config: Arc::new(config),
            socket,
            app_version: pled_harness_config::APP_VERSION.to_string(),
        };
        let core = pled_harness_daemon::build_core(&daemon_opts)
            .await
            .context("failed to build daemon core")?;
        pled_harness_daemon::run(daemon_opts, core)
            .await
            .context("daemon exited with error")
    })
}
