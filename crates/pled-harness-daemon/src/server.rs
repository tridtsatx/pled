//! Accept loop, idle timeout, signals.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use pled_harness_core::Core;
use pled_harness_sys::{ShutdownReason, ShutdownSignals};
use tokio::io::AsyncWriteExt;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::connection::{self, ServerControl};
use crate::idle_schedule::IdleSchedule;
use crate::remote::{self, RemoteApi};
use crate::wiring;
use crate::{DaemonError, DaemonOptions};

#[cfg(test)]
#[path = "server_tests.rs"]
mod server_tests;

const MAX_CONNECTIONS: usize = 64;
/// How often a pending graceful shutdown re-checks whether the running work
/// ([`Core::running_work`]) is done. Armed only while one is pending.
const GRACEFUL_IDLE_POLL_SECS: u64 = 2;

/// A session untouched this long (no running work, no subscriber) is dropped from memory
/// by [`Core::evict_idle_sessions`]; it reloads from the store on the next `Resume`.
const SESSION_MAX_IDLE: std::time::Duration = std::time::Duration::from_secs(3 * 60);

/// Serve until shutdown. Returns after cleanup.
pub async fn run(opts: DaemonOptions, core: Arc<Core>) -> Result<(), DaemonError> {
    let attach_store = wiring::shared_store(&opts.paths.db_file())?;
    let listener = bind_socket(&opts.socket).await?;

    let pid = std::process::id();
    let pid_file = opts.paths.pid_file();
    if let Some(parent) = pid_file.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(DaemonError::Io)?;
    }
    std::fs::write(&pid_file, format!("{pid}\n")).map_err(DaemonError::Io)?;

    log::info!(
        "daemon listening on {}",
        pled_harness_ipc::Endpoint::new(&opts.socket)
    );

    // Reload updates the registry in place, keeping these completion signals.
    let providers = core.providers();
    let reference = providers.reference();
    if core.network.online() {
        // Update detection: what the last check found, and a new check when one is due.
        core.update_at_start();
    }

    // Windows: a daemon run in the foreground also stops cleanly when its console window
    // is closed (a detached one has no console). Unix keeps SIGHUP's default.
    let mut shutdown_signals = ShutdownSignals::install(&[
        ShutdownReason::Terminate,
        ShutdownReason::Interrupt,
        #[cfg(windows)]
        ShutdownReason::Hangup,
    ])
    .map_err(DaemonError::Io)?;

    let admission = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let control = ServerControl {
        shutdown: CancellationToken::new(),
        graceful_shutdown: CancellationToken::new(),
        connections: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        app_version: opts.app_version.clone(),
        pid,
        host_name: connection::system_hostname(),
        paths: opts.paths.clone(),
        disconnected: Arc::new(tokio::sync::Notify::new()),
        attach_store,
        remote: RemoteApi::default(),
        config_stamp: connection::ConfigStamp::from_paths(&opts.paths),
    };
    let remote_runtime = core
        .network
        .permits_relay(&opts.config.remote.relay_url)
        .then(|| {
            remote::start(
                &opts,
                Arc::clone(&core),
                control.clone(),
                Arc::clone(&admission),
            )
        });

    // One-shot: sessions with enabled cron jobs come back with the daemon, so a
    // restart (an upgrade replacing an older daemon included) does not pause them.
    let core_for_cron = Arc::clone(&core);
    tokio::spawn(async move {
        core_for_cron.restore_scheduled_sessions().await;
    });
    let mut connection_tasks = JoinSet::new();

    // Idle housekeeping (shutdown, trim, eviction) sleeps until its next deadline;
    // there is no periodic poll. See `idle_schedule`.
    let mut schedule = IdleSchedule::new(
        std::time::Instant::now(),
        (opts.config.daemon.idle_timeout_secs > 0)
            .then(|| std::time::Duration::from_secs(opts.config.daemon.idle_timeout_secs)),
    );
    let graceful_token = control.graceful_shutdown.clone();
    let mut graceful_request: Pin<Box<dyn Future<Output = ()> + Send>> =
        Box::pin(graceful_token.cancelled());

    let core_for_watcher = Arc::clone(&core);
    let remote_for_watcher = control.remote.clone();
    let stamp_for_watcher = control.config_stamp.clone();
    let paths_for_watcher = opts.paths.clone();
    let _watcher = pled_harness_config::ConfigWatcher::watch(
        opts.paths.config_file(),
        std::time::Duration::from_millis(150),
        move |result| {
            let core = Arc::clone(&core_for_watcher);
            let remote = remote_for_watcher.clone();
            let stamp = stamp_for_watcher.clone();
            let paths = paths_for_watcher.clone();
            tokio::spawn(async move {
                match result {
                    Ok(mut new_cfg) => {
                        new_cfg.remote.enabled &=
                            core.network.permits_relay(&new_cfg.remote.relay_url);
                        remote.apply_config(&new_cfg.remote);
                        let mut api_keys = std::collections::BTreeMap::new();
                        for (id, pcfg) in &new_cfg.providers {
                            api_keys.insert(id.clone(), pled_harness_config::resolve_api_key(pcfg));
                        }
                        if let Err(e) = core.reload_config(new_cfg, &api_keys) {
                            log::warn!("config reload failed: {e}");
                        } else {
                            stamp.refresh(&paths);
                        }
                        let _ = core
                            .handle_global(&pled_harness_types::Request::ListMcpServers)
                            .await;
                        log::info!("reloaded configuration from disk");
                    }
                    Err(err) => {
                        log::error!("failed to parse configuration file: {err}");
                        core.broadcast_event(pled_harness_types::Event::Toast {
                            level: pled_harness_types::ToastLevel::Error,
                            title: "Configuration error".to_string(),
                            detail: Some(err.to_string()),
                        });
                    }
                }
            });
        },
    )
    .ok();

    let mut last_evictions = core.eviction_count();
    loop {
        let conns = control
            .connections
            .load(std::sync::atomic::Ordering::Relaxed);
        let graceful = control.graceful_shutdown.is_cancelled();

        if graceful && core.running_work().is_none() {
            log::info!("daemon shutting down: graceful shutdown requested and core is idle");
            break;
        }

        schedule.set_remote_enabled(control.remote.keeps_daemon_alive());
        schedule.observe(
            std::time::Instant::now(),
            conns,
            core.is_idle(),
            core.next_eviction_deadline(SESSION_MAX_IDLE),
        );
        let evictions = core.eviction_count();
        if evictions != last_evictions {
            last_evictions = evictions;
            schedule.memory_freed(std::time::Instant::now());
        }
        let due = schedule.due(std::time::Instant::now());
        if due.shutdown {
            log::info!(
                "daemon idle timeout of {}s reached; shutting down",
                opts.config.daemon.idle_timeout_secs
            );
            break;
        }
        if due.evict {
            let evicted = core.evict_idle_sessions(SESSION_MAX_IDLE);
            if evicted > 0 {
                log::info!("evicted {evicted} idle session(s) from memory");
                last_evictions = core.eviction_count();
                schedule.memory_freed(std::time::Instant::now());
            }
            schedule.eviction_pass_done(
                std::time::Instant::now(),
                core.next_eviction_deadline(SESSION_MAX_IDLE),
            );
        }
        if due.trim {
            release_freed_memory();
            schedule.trimmed();
        }

        // One-shot sleep to the next deadline. A connection closing or a session
        // changing status wakes the loop sooner and the deadlines are recomputed.
        let wake_at = schedule.next_deadline();
        let next_wake = async {
            match wake_at {
                Some(at) => tokio::time::sleep_until(at.into()).await,
                None => std::future::pending::<()>().await,
            }
        };

        let graceful_idle_timer = async {
            if graceful {
                tokio::time::sleep(std::time::Duration::from_secs(GRACEFUL_IDLE_POLL_SECS)).await;
            } else {
                std::future::pending::<()>().await;
            }
        };

        tokio::select! {
            reason = shutdown_signals.recv() => {
                log::info!("daemon received {reason} signal");
                break;
            }
            _ = control.shutdown.cancelled() => {
                log::info!("daemon shutdown requested via cancellation token");
                break;
            }
            _ = &mut graceful_request => {
                graceful_request = Box::pin(std::future::pending());
                if core.running_work().is_none() {
                    log::info!("daemon shutting down: graceful shutdown requested and core is idle");
                    break;
                }
                log::info!("daemon graceful shutdown requested; waiting for the core to go idle");
            }
            _ = graceful_idle_timer => {
                if core.running_work().is_none() {
                    log::info!("daemon shutting down: graceful shutdown requested and core is idle");
                    break;
                }
            }
            _ = next_wake => {}
            _ = control.disconnected.notified() => {}
            _ = control.remote.changed() => {}
            _ = core.activity().notified() => {}
            _ = providers.catalog_refresh_finished() => {
                schedule.catalog_finished(std::time::Instant::now());
            }
            _ = reference.load_finished() => {
                // A restored session may have seeded its gauge before the disk
                // copy arrived; a later refetch can change that window again.
                core.refresh_context_windows();
                schedule.catalog_finished(std::time::Instant::now());
            }
            task = connection_tasks.join_next(), if !connection_tasks.is_empty() => {
                if let Some(Err(error)) = task {
                    log::warn!("connection task failed: {error}");
                }
            }
            accept_res = listener.accept() => {
                match accept_res {
                    // A pending graceful shutdown keeps serving: its running work
                    // may take long, and a daemon that turned everyone away
                    // meanwhile would lock all clients out (they see a socket that
                    // accepts, so they do not spawn another one).
                    Ok(mut stream) => {
                        let permit = match Arc::clone(&admission).try_acquire_owned() {
                            Ok(permit) => permit,
                            Err(_) => {
                                log::warn!("daemon connection limit reached; rejecting client");
                                let _ = stream.shutdown().await;
                                continue;
                            }
                        };
                        schedule.connection_opened();
                        let core_clone = Arc::clone(&core);
                        let control_clone = control.clone();
                        connection_tasks.spawn(async move {
                            let _permit = permit;
                            connection::serve_connection(stream, core_clone, control_clone).await;
                        });
                    }
                    Err(err) => {
                        log::warn!("daemon listener accept error: {err}");
                    }
                }
            }
        }
    }

    control.shutdown.cancel();
    if let Some(runtime) = remote_runtime {
        runtime.shutdown().await;
    }
    while let Some(result) = connection_tasks.join_next().await {
        if let Err(error) = result {
            log::warn!("connection task failed during shutdown: {error}");
        }
    }
    drop(control);
    core.shutdown().await;
    pled_harness_telemetry::flush();
    wiring::release_store(&opts.paths.db_file());
    let _ = std::fs::remove_file(&opts.socket);
    let _ = std::fs::remove_file(&pid_file);

    Ok(())
}

/// Bind the listener (`pled_harness_ipc::bind`: a stale Unix socket is replaced, the new one
/// is private). A live daemon on the endpoint is `SocketBusy`; a path longer than the
/// platform's `sun_path` is `SocketPath`.
pub async fn bind_socket(
    path: &std::path::Path,
) -> Result<pled_harness_ipc::Listener, DaemonError> {
    // `bind` would only say "invalid argument" for a path over `sun_path`.
    pled_harness_config::socket::check_socket_path(path)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(DaemonError::Io)?;
    }
    pled_harness_ipc::bind(&pled_harness_ipc::Endpoint::new(path)).map_err(|source| {
        if source.kind() == std::io::ErrorKind::AddrInUse {
            DaemonError::SocketBusy {
                path: path.to_path_buf(),
            }
        } else {
            DaemonError::Bind {
                path: path.to_path_buf(),
                source,
            }
        }
    })
}

/// Hand freed heap pages back to the OS (registered Rust allocator hook such as
/// mimalloc's `mi_collect(true)`, plus glibc `malloc_trim(0)` on Linux GNU).
/// `IdleSchedule` schedules one trim after a burst, attached clients or not.
fn release_freed_memory() {
    pled_harness_sys::memory::release_freed_memory();
}
