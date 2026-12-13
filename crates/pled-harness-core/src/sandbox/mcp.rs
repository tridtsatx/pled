//! The sandbox of the daemon's MCP stdio servers.
//!
//! # Policy
//!
//! A stdio MCP server is an external process the model can reach, so with
//! `sandbox.mode` other than `off` it starts inside the OS sandbox like a `bash`
//! command (spec: "внешние процессы (bash, фоновые задачи, MCP stdio) — bwrap").
//!
//! The pool is daemon-wide: one running server answers every session, whatever
//! its project. A session's policy therefore cannot confine it, and no project
//! may widen it. Its policy is resolved from the user's own `[sandbox]` config
//! alone, with [`Paths::mcp_work_dir`] as the "project": the server's working
//! directory and its one writable root. Reach beyond that (a filesystem server
//! over a project, a toolchain in `$HOME` under `strict`) is granted the same
//! way as for commands, through `sandbox.allow_read` / `sandbox.allow_write`.
//! With `network = allowlist` the servers go through their own proxy.
//!
//! A refusal never runs a server bare: `strict` without a usable OS sandbox, a
//! policy that could not be resolved (everything refused) or a proxy that could
//! not start fail the server's start with the reason in its status. Under
//! `default` without an OS sandbox the servers run unconfined, as commands do.
//!
//! The policy is resolved when the daemon starts and when the `[sandbox]` config
//! changes. A changed policy stops running stdio servers so their next use
//! starts them under the new policy; in-flight calls of those servers fail.
//!
//! [`Paths::mcp_work_dir`]: pled_harness_config::Paths::mcp_work_dir

use std::path::PathBuf;
use std::sync::Arc;

use pled_harness_mcp::McpPool;
use pled_harness_sandbox::private_tmp_path;
use pled_harness_types::SessionId;

use super::{SandboxCtl, compute, proxy};

/// The name the MCP servers' proxy socket and private tmp dir are keyed by.
const MCP_KEY: &str = "mcp";

pub(super) struct SessionCli {
    pub(super) socket: PathBuf,
    pub(super) exe: PathBuf,
}

impl crate::Core {
    /// Bind the task environment and the session sandbox to the same daemon.
    /// Called once, before the daemon accepts its first session.
    pub fn configure_mcp_cli(&self, socket: PathBuf, exe: PathBuf) -> std::io::Result<()> {
        // A task can run in any cwd. Resolve the parent before bind, not a stale
        // socket file. On Windows the original spelling keys the named pipe.
        #[cfg(unix)]
        let socket = {
            let path = std::path::absolute(socket)?;
            let invalid = || std::io::Error::other("invalid daemon socket path");
            let parent = pled_harness_sandbox::resolve_path(path.parent().ok_or_else(invalid)?)
                .map_err(std::io::Error::other)?;
            parent.join(path.file_name().ok_or_else(invalid)?)
        };
        let cli = self.sandbox.cli.get_or_init(|| SessionCli { socket, exe });
        self.deps.tasks.set_daemon_socket(cli.socket.clone());
        Ok(())
    }
}

impl SessionCli {
    #[cfg(unix)]
    pub(super) fn allow_in(&self, policy: &mut pled_harness_sandbox::SandboxPolicy) {
        use std::os::unix::fs::FileTypeExt;
        // Never turn a replaced file (directory or symlink) into a subtree grant.
        for path in [&self.socket, &self.exe] {
            let Ok(meta) = path.symlink_metadata() else {
                continue;
            };
            let expected = if path == &self.socket {
                meta.file_type().is_socket()
            } else {
                meta.is_file()
            };
            if !expected {
                continue;
            }
            if policy.read_scope == super::ReadScope::Listed {
                if path == &self.socket {
                    policy.daemon_socket = Some(path.clone());
                }
                if !policy.read_only_roots.contains(path) {
                    policy.read_only_roots.push(path.clone());
                }
            }
            // Pin both files read-only even under a writable project or the
            // private /tmp mount, which otherwise hides the daemon's socket.
            if !policy.denied_write.contains(path) {
                policy.denied_write.push(path.clone());
            }
        }
    }
}

impl super::SessionSandbox {
    pub(crate) fn configure_cli_env(
        &self,
        spec: &mut pled_harness_exec::TaskSpec,
        session: &crate::Session,
    ) {
        let Some(cli) = self.ctl.as_ref().and_then(|ctl| ctl.cli.get()) else {
            return;
        };
        spec.env
            .push(("PLED_LANGUAGE".into(), session.config.ui.language.clone()));
        #[cfg(windows)]
        if spec.sandbox.is_some() {
            crate::core::mcp_cli::windows::configure(spec, session);
        }
        // A desktop/service launch need not have the installation directory on PATH.
        if let Some(dir) = cli.exe.parent() {
            let path = std::env::var_os("PATH");
            let dirs = path.as_ref().into_iter().flat_map(std::env::split_paths);
            if let Ok(path) = std::env::join_paths(std::iter::once(dir.to_owned()).chain(dirs)) {
                spec.env
                    .push(("PATH".into(), path.to_string_lossy().into_owned()));
            }
        }
    }
}

impl SandboxCtl {
    /// Retire the direct loopback listener after MCP servers have stopped.
    #[cfg(windows)]
    pub(crate) async fn cleanup_mcp(&self) {
        self.mcp.lock().await.proxy = None;
    }

    #[cfg(unix)]
    pub(super) fn for_session(&self, mut outcome: super::Outcome) -> super::Outcome {
        if outcome.resolved
            && outcome.policy.is_enforced()
            && let Some(cli) = self.cli.get()
        {
            cli.allow_in(Arc::make_mut(&mut outcome.policy));
        }
        outcome
    }

    /// Resolve the MCP servers' policy from the live config and hand its launch
    /// to `pool` (`None` when nothing is enforced). See the module docs.
    pub(crate) async fn refresh_mcp(self: &Arc<Self>, pool: &Arc<McpPool>) {
        let mut state = self.mcp.lock().await;
        let ctl = self.clone();
        let previous = state
            .resolved
            .then(|| (state.policy.clone(), state.status.clone()));
        let tmp = private_tmp_path(&self.tmp_base, MCP_KEY);
        let outcome = tokio::task::spawn_blocking(move || {
            let dir = ctl.mcp_dir.clone();
            let dir_error = std::fs::create_dir_all(&dir).err();
            let (previous, previous_status) = match previous {
                Some((policy, status)) => (Some(policy), status),
                None => (None, None),
            };
            let mut outcome = compute(&ctl, &dir, &tmp, previous, previous_status);
            outcome.status.warnings.extend(
                dir_error
                    .map(|err| format!("cannot create the MCP work dir {}: {err}", dir.display())),
            );
            outcome
        })
        .await;
        let Ok(mut outcome) = outcome else {
            log::error!("MCP sandbox resolution panicked; the servers keep their confinement");
            return;
        };

        let key = SessionId::new(MCP_KEY);
        let warning = proxy::reconcile_proxy(&mut state, self, &key, &outcome.policy);
        outcome.status.warnings.extend(warning);
        let launch = proxy::launch_for(&state, &outcome.policy, self);
        for warning in &outcome.status.warnings {
            log::warn!("MCP sandbox: {warning}");
        }
        state.policy = outcome.policy;
        state.status = Some(outcome.status);
        state.resolved = outcome.resolved;
        pool.set_sandbox(launch).await;
    }
}
