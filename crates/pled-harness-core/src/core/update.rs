//! Release checks at daemon start and on activity, never on a timer. The attempt
//! limits automatic requests; only an answer refreshes the version shown to clients.

use std::sync::{Arc, Mutex, MutexGuard};

use pled_harness_types::{
    Config, Event, Reply, Request, UpdatePhase, UpdateSource, UpdateStatus, now_ms, version_newer,
};
use pled_harness_update::{CheckState, Release, UpdateError};

use super::Core;

#[cfg(test)]
#[path = "update_tests.rs"]
mod update_tests;

/// What an activity tick does.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Idle,
    Check,
    Install,
}

/// The decision, free of I/O: a check when one is due, an install when `auto` is on and
/// a newer release is known; neither while a turn runs.
pub(crate) fn next_step(
    config: &Config,
    status: &UpdateStatus,
    check_due: bool,
    running_turns: u32,
) -> Step {
    if running_turns > 0 || !config.update.check {
        return Step::Idle;
    }
    if check_due {
        return Step::Check;
    }
    let installed = matches!(status.phase, UpdatePhase::Installed { .. });
    if config.update.auto && status.can_auto && status.available() && !installed {
        Step::Install
    } else {
        Step::Idle
    }
}

/// Claiming a run and checking its deadline must see the same state.
pub(crate) struct UpdateService(Mutex<UpdateState>);

#[derive(Default)]
struct UpdateState {
    status: UpdateStatus,
    started: bool,
    attempted_at: Option<i64>,
    /// A turn may have started during the check. Consume the listing once, without
    /// another automatic GET or trusting download metadata from the state file.
    pending: Option<Release>,
}

impl UpdateService {
    pub(crate) fn new() -> Self {
        Self(Mutex::new(UpdateState {
            status: UpdateStatus {
                current: pled_harness_update::CURRENT_VERSION.to_string(),
                variant: pled_harness_update::own_variant(pled_harness_config::BUILD_VARIANT)
                    .to_string(),
                ..UpdateStatus::default()
            },
            ..UpdateState::default()
        }))
    }

    fn lock(&self) -> MutexGuard<'_, UpdateState> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl UpdateState {
    fn busy(&self) -> bool {
        matches!(
            self.status.phase,
            UpdatePhase::Checking | UpdatePhase::Installing
        )
    }

    fn step(&self, config: &Config, turns: u32) -> Step {
        if !self.started || self.busy() {
            return Step::Idle;
        }
        let due = CheckState {
            attempted_at: self.attempted_at,
            checked_at: self.status.checked_at,
            latest: None,
        }
        .due(now_secs());
        if !due && self.pending.is_none() {
            return Step::Idle;
        }
        next_step(config, &self.status, due, turns)
    }

    fn begin_install(&mut self) -> Run {
        self.status.phase = UpdatePhase::Installing;
        Run::Install(self.pending.take())
    }

    fn begin_check(&mut self, automatic: bool) -> Run {
        self.status.phase = UpdatePhase::Checking;
        self.pending = None;
        self.attempted_at = Some(now_secs());
        Run::Check {
            automatic,
            saved: CheckState {
                attempted_at: self.attempted_at,
                checked_at: self.status.checked_at,
                latest: self.status.latest.clone(),
            },
        }
    }
}

fn now_secs() -> i64 {
    (now_ms() / 1000) as i64
}

impl Core {
    /// Answers `UpdateStatus`, `UpdateCheck` and `UpdateInstall`.
    pub(crate) fn handle_update(&self, req: &Request) -> Option<Reply> {
        let core = self.self_weak.get().and_then(std::sync::Weak::upgrade)?;
        let mut state = core.update.lock();
        match req {
            Request::UpdateStatus => {}
            Request::UpdateCheck => {
                if !state.busy() {
                    core.spawn_update_run(state.begin_check(false));
                }
            }
            Request::UpdateInstall => {
                if !state.status.can_auto {
                    return Some(Reply::Error {
                        message: not_installable(&state.status),
                    });
                }
                if state.status.available() && !state.busy() {
                    core.spawn_update_run(state.begin_install());
                }
            }
            _ => return None,
        }
        Some(Reply::UpdateStatus(Box::new(state.status.clone())))
    }

    /// Load the deadline and the owner before exposing a cached release to clients.
    pub fn update_at_start(self: &Arc<Self>) {
        let saved = CheckState::load(&self.deps.paths.update_state_file());
        let (can_auto, source) = installation();
        {
            let mut state = self.update.lock();
            state.attempted_at = saved.attempted_at;
            state.status.latest = saved.latest;
            state.status.checked_at = saved.checked_at;
            state.status.can_auto = can_auto;
            state.status.source = source;
            state.started = true;
        }
        self.update_activity();
    }

    /// A turn started or ended. Never walk the sessions under the update lock.
    pub(crate) fn update_activity(self: &Arc<Self>) {
        let config = self.config();
        if self.update.lock().step(&config, 0) == Step::Idle {
            return;
        }
        let turns = self.running_work().turns;
        let mut state = self.update.lock();
        let run = match state.step(&config, turns) {
            Step::Check => state.begin_check(true),
            Step::Install => state.begin_install(),
            Step::Idle => return,
        };
        self.spawn_update_run(run);
    }

    fn spawn_update_run(self: &Arc<Self>, run: Run) {
        let core = Arc::clone(self);
        tokio::spawn(async move {
            let phase = core.run_update(run).await.unwrap_or_else(|message| {
                log::warn!("update: {message}");
                UpdatePhase::Failed { message }
            });
            let mut state = core.update.lock();
            state.status.phase = phase;
            core.emit_global(Event::UpdateStatus(Box::new(state.status.clone())));
        });
    }

    async fn run_update(&self, run: Run) -> Result<UpdatePhase, String> {
        let config = self.config();
        let base = &config.update.base_url;
        if let Run::Check { saved, automatic } = &run {
            // Commit before even building the client: invalid proxies and interrupted
            // requests must not send us straight back here after a restart.
            if let Err(err) = saved.save(&self.deps.paths.update_state_file()) {
                if *automatic {
                    return Err(err.to_string());
                }
                log::warn!("cannot save the update attempt: {err}");
            }
        }
        let client = pled_harness_update::http_client(config.provider.proxy.as_deref())?;
        self.request_update(&client, base, run)
            .await
            .map_err(|err| err.to_string())
    }

    async fn request_update(
        &self,
        client: &reqwest::Client,
        base: &str,
        run: Run,
    ) -> Result<UpdatePhase, UpdateError> {
        let releases;
        let release = if let Run::Install(Some(pending)) = &run {
            pending
        } else {
            releases = pled_harness_update::fetch_listing(client, base).await?;
            let variant = pled_harness_update::own_variant(pled_harness_config::BUILD_VARIANT);
            let release = pled_harness_update::newest(&releases, variant);
            if let Run::Check {
                automatic,
                mut saved,
            } = run
            {
                let latest = release
                    .map(|r| r.version.clone())
                    .or_else(|| dev_latest(&releases, variant));
                saved.record(now_secs(), latest);
                if let Err(err) = saved.save(&self.deps.paths.update_state_file()) {
                    log::warn!("cannot save the update check state: {err}");
                }
                let (can_auto, source) = installation();
                let config = self.config();
                let turns = self.running_work().turns;
                let mut state = self.update.lock();
                state.status.latest = saved.latest;
                state.status.checked_at = saved.checked_at;
                state.status.can_auto = can_auto;
                state.status.source = source;
                let Some(release) = release.filter(|_| can_auto && state.status.available()) else {
                    return Ok(UpdatePhase::Idle);
                };
                if !automatic || next_step(&config, &state.status, false, turns) != Step::Install {
                    state.pending = Some(release.clone());
                    return Ok(UpdatePhase::Idle);
                }
                state.status.phase = UpdatePhase::Installing;
                release
            } else {
                // A manual install after a restart has only the displayed version.
                release.ok_or_else(|| UpdateError::NoRelease {
                    variant: variant.to_string(),
                })?
            }
        };
        if !version_newer(&release.version, pled_harness_update::CURRENT_VERSION) {
            return Ok(UpdatePhase::Idle);
        }
        let exe = pled_harness_update::replaceable_exe()?;
        let done = pled_harness_update::install(client, base, release, &exe).await?;
        log::info!(
            "updated Pled Harness to {} at {}",
            done.version,
            done.path.display()
        );
        Ok(UpdatePhase::Installed {
            version: done.version,
        })
    }
}

enum Run {
    Check { automatic: bool, saved: CheckState },
    Install(Option<Release>),
}

fn installation() -> (bool, UpdateSource) {
    match pled_harness_update::replaceable_exe() {
        Ok(_) => (
            pled_harness_config::BUILD_VARIANT != "dev",
            UpdateSource::default(),
        ),
        Err(reason) => (false, reason.update_source()),
    }
}

/// The published variants, Windows' included there.
#[cfg(windows)]
const FAMILY: &[&str] = &["windows-v3", "windows-v2", "v3", "v4", "musl"];
#[cfg(not(windows))]
const FAMILY: &[&str] = &["v3", "v4", "musl"];

/// The newest release of any variant, for builds that are not a published variant.
fn dev_latest(releases: &[Release], variant: &str) -> Option<String> {
    if variant != "dev" {
        return None;
    }
    FAMILY
        .iter()
        .filter_map(|v| pled_harness_update::newest(releases, v))
        .map(|r| r.version.clone())
        .max_by_key(|v| pled_harness_types::parse_version(v))
}

fn not_installable(status: &UpdateStatus) -> String {
    match &status.source {
        UpdateSource::Managed(owner) => format!("update Pled Harness with {owner}"),
        UpdateSource::PackageManager => "update Pled Harness with your package manager".into(),
        UpdateSource::Shell | UpdateSource::PowerShell => {
            let reason = if status.variant == "dev" {
                "this build is not a published release"
            } else {
                "this Pled Harness cannot replace itself here"
            };
            format!("{reason}; {}", status.source.command().unwrap_or_default())
        }
    }
}
