//! The sandbox as the session sees it: one policy per session, re-resolved at
//! the start of every turn, and the requests that read or change the user's
//! consent to a project's `.pled/sandbox.toml`.
//!
//! [`SandboxCtl`] is the daemon-wide half (live `[sandbox]` config, the consent
//! store, the host facts resolution needs); [`SessionSandbox`] is the
//! per-session half (the current policy and the last status shown to clients).
//!
//! # Fail safe
//!
//! A failed resolution never loosens anything. With a policy already resolved
//! the session keeps it and the status says so; with none (first resolution,
//! e.g. the project directory is gone or `HOME` is unset) an enforced mode
//! falls back to a policy that refuses every read and write. Only a config of
//! `mode = "off"` falls back to an off policy.
//!
//! # Economy
//!
//! No timers: resolution runs when a session opens, when a turn starts and on
//! the consent requests, on a blocking thread, and costs a few dozen `stat`
//! calls plus one small file read. Only a changed policy or status is emitted.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use pled_harness_config::Paths;
use pled_harness_i18n::t;
use pled_harness_sandbox::{
    ConsentError, ConsentStore, ReadScope, ResolveEnv, ResolveRequest, Resolved, SandboxLaunch,
    os_sandbox_status, private_tmp_path, resolve_policy, sandbox_status,
};
use pled_harness_types::{
    Event, NetworkPolicy, SandboxConfig, SandboxDegraded, SandboxMode, SandboxPolicy,
    SandboxStatus, SessionId, ToastLevel,
};

use crate::session::Session;

/// Daemon-wide sandbox state, shared by every session of a [`crate::core::Core`].
pub struct SandboxCtl {
    config: RwLock<SandboxConfig>,
    consent_file: PathBuf,
    /// The approvals, as last read from or written to `consent_file`. The lock
    /// also serializes approve/revoke, which re-read the file first so a second
    /// daemon's decision is not overwritten.
    consent: Mutex<ConsentStore>,
    /// `Err` holds why resolution is impossible (no usable home directory).
    env: Result<ResolveEnv, String>,
    tmp_base: PathBuf,
    /// Where each session's allowlist proxy listens.
    #[cfg(unix)]
    runtime_dir: PathBuf,
    /// Only commands of a session get the daemon endpoint, never MCP servers.
    cli: std::sync::OnceLock<mcp::SessionCli>,
    /// Serializes resolution, proxy replacement and retirement of the old clients.
    mcp: tokio::sync::Mutex<State>,
    mcp_dir: PathBuf,
}

impl SandboxCtl {
    pub fn new(paths: &Paths, config: &SandboxConfig) -> Arc<Self> {
        let consent_file = paths.sandbox_consent_file();
        let consent = ConsentStore::load(&consent_file).unwrap_or_else(|err| {
            // Nothing approved: the safe reading of an unreadable store.
            log::warn!("sandbox consent store ignored: {err}");
            ConsentStore::default()
        });
        let env = ResolveEnv::from_process()
            .map(|mut env| {
                env.own_secret_files = vec![paths.providers_file(), paths.auth_file()];
                env.own_protected_files = vec![paths.config_file(), consent_file.clone()];
                env.own_read_dirs = vec![paths.spool_dir(), paths.tool_output_dir()];
                env
            })
            .map_err(|err| err.to_string());
        let ctl = Arc::new(Self {
            config: RwLock::new(config.clone()),
            consent_file,
            consent: Mutex::new(consent),
            env,
            tmp_base: paths.sandbox_tmp_base(),
            #[cfg(unix)]
            runtime_dir: paths.runtime_dir.clone(),
            cli: std::sync::OnceLock::new(),
            mcp: tokio::sync::Mutex::new(State::new(Arc::new(SandboxPolicy::off(
                PathBuf::new(),
                PathBuf::new(),
            )))),
            mcp_dir: paths.mcp_work_dir(),
        });
        ctl.sweep_tmp();
        ctl
    }

    /// The config new resolutions use; sessions pick it up at their next turn.
    /// `true` when it differs from the one it replaces.
    pub fn set_config(&self, config: &SandboxConfig) -> bool {
        let mut slot = self.config.write().unwrap_or_else(|p| p.into_inner());
        let changed = *slot != *config;
        *slot = config.clone();
        changed
    }

    /// Private tmp dirs of a previous daemon run: nothing is running in them
    /// now, so they go. Called once, at start.
    fn sweep_tmp(&self) {
        let Ok(entries) = std::fs::read_dir(&self.tmp_base) else {
            return;
        };
        for entry in entries.flatten() {
            let _ = pled_harness_sandbox::remove_private_tmp(&entry.path());
        }
    }

    /// Probe the OS runner (runs `bwrap` once per process) so its status is
    /// known before the first session resolves. Idempotent.
    pub async fn probe_os(&self) {
        let _ = tokio::task::spawn_blocking(pled_harness_sandbox::probe_os_sandbox).await;
    }

    #[cfg(unix)]
    fn proxy_socket(&self, session: &SessionId) -> PathBuf {
        let name = private_tmp_path(Path::new(""), session.as_str());
        pled_harness_config::socket::fit_socket_path(
            self.runtime_dir
                .join(format!("sbx-{}.sock", name.to_string_lossy())),
        )
    }

    fn config(&self) -> SandboxConfig {
        self.config
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn approve(&self, project: &Path, sha256: &str) -> Result<(), ConsentError> {
        let mut guard = self.consent.lock().unwrap_or_else(|p| p.into_inner());
        let mut store = ConsentStore::load(&self.consent_file)?;
        store.approve(project.to_path_buf(), sha256.to_owned());
        store.save(&self.consent_file)?;
        *guard = store;
        Ok(())
    }

    fn revoke(&self, project: &Path) -> Result<(), ConsentError> {
        let mut guard = self.consent.lock().unwrap_or_else(|p| p.into_inner());
        let mut store = ConsentStore::load(&self.consent_file)?;
        if store.revoke(project) {
            store.save(&self.consent_file)?;
        }
        *guard = store;
        Ok(())
    }
}

/// What a resolution produced.
struct Outcome {
    policy: Arc<SandboxPolicy>,
    status: SandboxStatus,
    /// The policy came from a real resolution, not the fail-safe fallback.
    resolved: bool,
}

struct State {
    policy: Arc<SandboxPolicy>,
    status: Option<SandboxStatus>,
    resolved: bool,
    /// What spawned commands run under; follows `policy` and `proxy`.
    launch: Option<Arc<SandboxLaunch>>,
    /// Running exactly while the policy's network is an allowlist.
    #[cfg(any(unix, windows))]
    proxy: Option<proxy::Proxy>,
    /// The degraded state a transcript notice was last shown for.
    notified: Option<SandboxDegraded>,
}

/// The per-session sandbox. `Default` is "no sandbox wired" (tests): an off
/// policy and no refreshing.
pub struct SessionSandbox {
    ctl: Option<Arc<SandboxCtl>>,
    tmp_dir: PathBuf,
    state: Mutex<State>,
}

impl Default for SessionSandbox {
    fn default() -> Self {
        Self {
            ctl: None,
            tmp_dir: PathBuf::new(),
            state: Mutex::new(State::new(Arc::new(SandboxPolicy::off(
                PathBuf::new(),
                PathBuf::new(),
            )))),
        }
    }
}

impl State {
    fn new(policy: Arc<SandboxPolicy>) -> Self {
        Self {
            policy,
            status: None,
            resolved: false,
            launch: None,
            #[cfg(any(unix, windows))]
            proxy: None,
            notified: None,
        }
    }
}

impl SessionSandbox {
    pub fn new(ctl: Arc<SandboxCtl>, session: &SessionId) -> Self {
        let tmp_dir = private_tmp_path(&ctl.tmp_base, session.as_str());
        Self {
            ctl: Some(ctl),
            tmp_dir,
            state: Mutex::new(State::new(Arc::new(SandboxPolicy::off(
                PathBuf::new(),
                PathBuf::new(),
            )))),
        }
    }

    /// The policy tools and runners enforce right now.
    pub fn policy(&self) -> Arc<SandboxPolicy> {
        self.lock().policy.clone()
    }

    /// The sandbox a command spawned now runs under; `None` when nothing is
    /// enforced (or no sandbox is wired). Handed to `TaskSpec.sandbox`.
    pub fn launch(&self) -> Option<Arc<SandboxLaunch>> {
        self.lock().launch.clone()
    }

    /// The status last sent to clients; `None` before the first resolution.
    pub fn status(&self) -> Option<SandboxStatus> {
        self.lock().status.clone()
    }

    /// Remove the private tmp dir (the session is closing).
    pub(crate) async fn cleanup(&self) {
        if self.ctl.is_none() {
            return;
        }
        {
            // Stops the proxy and removes its Unix socket, when present.
            let mut state = self.lock();
            #[cfg(any(unix, windows))]
            {
                state.proxy = None;
            }
            state.launch = None;
        }
        let dir = self.tmp_dir.clone();
        let _ = tokio::task::spawn_blocking(move || pled_harness_sandbox::remove_private_tmp(&dir))
            .await;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// Re-resolve `session`'s policy from the live config, the project file and
/// the consent store. Emits `Event::SandboxStatus` when the policy or what
/// clients are shown changed, and a transcript notice when the OS sandbox
/// became unavailable. `None` when the session has no sandbox wired.
pub(crate) async fn refresh(session: &Session) -> Option<SandboxStatus> {
    let sandbox = &session.sandbox;
    let ctl = sandbox.ctl.clone()?;
    let proxy_ctl = ctl.clone();
    let cwd = session.meta().cwd;
    let tmp = sandbox.tmp_dir.clone();
    let (previous, previous_status) = {
        let state = sandbox.lock();
        (
            state.resolved.then(|| state.policy.clone()),
            state.status.clone(),
        )
    };
    let outcome = tokio::task::spawn_blocking(move || {
        let outcome = compute(&ctl, &cwd, &tmp, previous, previous_status);
        #[cfg(unix)]
        let outcome = ctl.for_session(outcome);
        outcome
    })
    .await;
    let Ok(mut outcome) = outcome else {
        log::error!("sandbox resolution panicked; keeping the current policy");
        return sandbox.status();
    };

    let (changed, notice) = {
        let mut state = sandbox.lock();
        let warning = proxy::reconcile_proxy(&mut state, &proxy_ctl, &session.id, &outcome.policy);
        outcome.status.warnings.extend(warning);
        state.launch = proxy::launch_for(&state, &outcome.policy, &proxy_ctl);
        let changed =
            *state.policy != *outcome.policy || state.status.as_ref() != Some(&outcome.status);
        let notice = if state.notified == outcome.status.degraded {
            None
        } else {
            state.notified = outcome.status.degraded.clone();
            outcome.status.degraded.clone()
        };
        state.policy = outcome.policy.clone();
        state.status = Some(outcome.status.clone());
        state.resolved = outcome.resolved;
        (changed, notice)
    };
    if changed {
        session
            .events
            .emit(Event::SandboxStatus(Box::new(outcome.status.clone())));
    }
    if let (Some(degraded), Some(main)) = (notice, session.main_agent()) {
        let (level, text) = degraded_notice(&degraded);
        session.emit_notice(&main, level, text);
    }
    Some(outcome.status)
}

fn degraded_notice(degraded: &SandboxDegraded) -> (ToastLevel, String) {
    let reason = &degraded.reason;
    if degraded.commands_refused {
        (
            ToastLevel::Error,
            t!("common-sandbox-strict-unavailable", reason = reason),
        )
    } else {
        (
            ToastLevel::Warn,
            t!("common-sandbox-default-unavailable", reason = reason),
        )
    }
}

/// The blocking half of [`refresh`].
fn compute(
    ctl: &SandboxCtl,
    cwd: &Path,
    tmp: &Path,
    previous: Option<Arc<SandboxPolicy>>,
    previous_status: Option<SandboxStatus>,
) -> Outcome {
    let mut tmp_warning = None;
    if !tmp.exists()
        && let Err(err) = pled_harness_sandbox::create_private_tmp(tmp)
    {
        tmp_warning = Some(t!(
            "sandbox-tmp-failed",
            path = tmp.to_string_lossy(),
            error = err.to_string()
        ));
    }
    let config = ctl.config();
    let os = os_sandbox_status();
    let attempt = match &ctl.env {
        Err(reason) => Err(reason.clone()),
        Ok(env) => {
            let consent = ctl.consent.lock().unwrap_or_else(|p| p.into_inner());
            resolve_policy(&ResolveRequest {
                config: &config,
                project_root: cwd,
                consent: &consent,
                env,
                tmp_dir: tmp,
            })
            .map_err(|err| err.to_string())
        }
    };
    let mut outcome = match attempt {
        Ok(resolved) => Outcome {
            status: sandbox_status(&resolved, os.as_ref()),
            policy: Arc::new(resolved.policy),
            resolved: true,
        },
        Err(reason) => fail_safe(
            &config,
            cwd,
            tmp,
            previous,
            previous_status,
            &reason,
            os.as_ref(),
        ),
    };
    outcome.status.warnings.extend(tmp_warning);
    outcome
}

/// The outcome of a resolution that failed; see the module docs.
fn fail_safe(
    config: &SandboxConfig,
    cwd: &Path,
    tmp: &Path,
    previous: Option<Arc<SandboxPolicy>>,
    previous_status: Option<SandboxStatus>,
    reason: &str,
    os: Option<&pled_harness_sandbox::OsSandboxStatus>,
) -> Outcome {
    log::warn!(
        "sandbox policy not resolved for {}: {reason}",
        cwd.display()
    );
    // On Windows a stale default/off launch would run the next strict command bare.
    #[cfg(windows)]
    let previous = previous.filter(|policy| policy.mode == config.mode);
    if let (Some(policy), Some(mut status)) = (previous, previous_status) {
        let warning = t!("sandbox-policy-retained");
        status.warnings.retain(|w| !w.starts_with(&warning));
        status.warnings.push(format!("{warning}: {reason}"));
        return Outcome {
            policy,
            status,
            resolved: true,
        };
    }
    let policy = match config.mode {
        SandboxMode::Off => SandboxPolicy::off(cwd.to_path_buf(), tmp.to_path_buf()),
        SandboxMode::Default | SandboxMode::Strict => SandboxPolicy {
            mode: config.mode,
            project_root: cwd.to_path_buf(),
            tmp_dir: tmp.to_path_buf(),
            writable_roots: Vec::new(),
            read_only_roots: Vec::new(),
            read_scope: ReadScope::Listed,
            denied_read: Vec::new(),
            denied_write: Vec::new(),
            network: NetworkPolicy::Blocked,
            daemon_socket: None,
            case_insensitive_paths: false,
        },
    };
    let mut status = sandbox_status(
        &Resolved {
            policy: policy.clone(),
            warnings: Vec::new(),
            pending_consent: None,
            consent_approved: false,
        },
        os,
    );
    status.warnings.push(match config.mode {
        SandboxMode::Off => t!("sandbox-policy-failed", reason = reason),
        SandboxMode::Default | SandboxMode::Strict => t!("sandbox-policy-blocked", reason = reason),
    });
    Outcome {
        policy: Arc::new(policy),
        status,
        resolved: false,
    }
}

mod mcp;
mod proxy;
mod requests;

pub(crate) use requests::handle_request;

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod sandbox_tests;
