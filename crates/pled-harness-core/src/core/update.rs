//! Release checks at daemon start and on activity, never on a timer. The attempt
//! limits automatic requests; only an answer refreshes the version shown to clients.

use std::sync::{Arc, Mutex, MutexGuard};

use pled_harness_types::{
    Config, Event, Reply, Request, UpdateChannel, UpdatePhase, UpdateSource, UpdateStatus, now_ms,
    version_newer,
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
    /// Monotonic token so a cancelled/superseded run can never overwrite a newer run's phase.
    run_id: u64,
}

impl UpdateService {
    pub(crate) fn new() -> Self {
        Self(Mutex::new(UpdateState {
            status: UpdateStatus {
                current: pled_harness_update::CURRENT_VERSION.to_string(),
                variant: pled_harness_update::own_variant(pled_harness_config::BUILD_VARIANT)
                    .to_string(),
                channel: UpdateChannel::Stable,
                running_channel: pled_harness_update::CURRENT_CHANNEL,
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
        let channel_changed = self.status.channel != config.update.channel;
        let due = channel_changed
            || CheckState {
                attempted_at: self.attempted_at,
                checked_at: self.status.checked_at,
                latest: None,
                channel: self.status.channel,
            }
            .due(now_secs());
        if !due && self.pending.is_none() {
            return Step::Idle;
        }
        next_step(config, &self.status, due, turns)
    }

    fn begin_install(&mut self) -> Run {
        let channel = self.status.channel;
        self.run_id = self.run_id.wrapping_add(1);
        let id = self.run_id;
        self.status.phase = UpdatePhase::Installing;
        Run::Install {
            id,
            channel,
            pending: self.pending.take(),
        }
    }

    fn begin_check(&mut self, automatic: bool, channel: UpdateChannel) -> Run {
        if self.status.channel != channel {
            self.status.channel = channel;
            self.status.latest = None;
            self.status.target_channel = None;
            self.status.checked_at = None;
        }
        self.run_id = self.run_id.wrapping_add(1);
        let id = self.run_id;
        self.status.phase = UpdatePhase::Checking;
        self.pending = None;
        self.attempted_at = Some(now_secs());
        Run::Check {
            id,
            automatic,
            channel,
            saved: CheckState {
                attempted_at: self.attempted_at,
                checked_at: self.status.checked_at,
                latest: self.status.latest.clone(),
                channel,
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
        let channel = core.config().update.channel;
        let mut state = core.update.lock();
        state.status.channel = channel;
        match req {
            Request::UpdateStatus => {}
            Request::UpdateCheck => {
                if !state.busy() {
                    core.spawn_update_run(state.begin_check(false, channel));
                }
            }
            Request::UpdateInstall => {
                if !state.status.can_auto {
                    return Some(Reply::Error {
                        message: not_installable(&state.status),
                    });
                }
                if state.status.can_install_target() && !state.busy() {
                    core.spawn_update_run(state.begin_install());
                }
            }
            _ => return None,
        }
        Some(Reply::UpdateStatus(Box::new(state.status.clone())))
    }

    /// Reacts to `[update]` changes after config reload: invalidates cached listing and
    /// immediately re-checks when `update.channel` changes.
    pub(crate) fn update_config_changed(&self, previous: &Config, next: &Config) {
        if previous.update == next.update {
            return;
        }
        let Some(core) = self.self_weak.get().and_then(std::sync::Weak::upgrade) else {
            return;
        };
        let channel_changed = previous.update.channel != next.update.channel;
        let emit = {
            let mut state = core.update.lock();
            state.status.channel = next.update.channel;
            if channel_changed && !matches!(state.status.phase, UpdatePhase::Installing) {
                state.pending = None;
                state.attempted_at = None;
                state.status.latest = None;
                state.status.target_channel = None;
                state.status.checked_at = None;
                if state.started {
                    let run = state.begin_check(false, next.update.channel);
                    core.spawn_update_run(run);
                } else {
                    state.run_id = state.run_id.wrapping_add(1);
                    state.status.phase = UpdatePhase::Idle;
                }
            }
            state.status.clone()
        };
        core.emit_global(Event::UpdateStatus(Box::new(emit)));
    }

    /// Load the deadline and the owner before exposing a cached release to clients.
    pub fn update_at_start(self: &Arc<Self>) {
        let saved = CheckState::load(&self.deps.paths.update_state_file());
        let configured = self.config().update.channel;
        let same_channel = saved.channel == configured;
        let (can_auto, source) = installation();
        {
            let mut state = self.update.lock();
            state.status.channel = configured;
            state.status.running_channel = pled_harness_update::CURRENT_CHANNEL;
            if same_channel {
                state.attempted_at = saved.attempted_at;
                state.status.latest = saved.latest;
                state.status.checked_at = saved.checked_at;
                state.status.target_channel = state.status.latest.as_ref().map(|_| configured);
            } else {
                state.attempted_at = None;
                state.status.latest = None;
                state.status.checked_at = None;
                state.status.target_channel = None;
            }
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
            Step::Check => state.begin_check(true, config.update.channel),
            Step::Install => state.begin_install(),
            Step::Idle => return,
        };
        self.spawn_update_run(run);
    }

    fn spawn_update_run(self: &Arc<Self>, run: Run) {
        let run_id = run.id();
        let core = Arc::clone(self);
        tokio::spawn(async move {
            let phase = core.run_update(run).await.unwrap_or_else(|message| {
                log::warn!("update: {message}");
                UpdatePhase::Failed { message }
            });
            let mut state = core.update.lock();
            if state.run_id != run_id {
                return;
            }
            state.status.phase = phase;
            core.emit_global(Event::UpdateStatus(Box::new(state.status.clone())));
        });
    }

    async fn run_update(&self, run: Run) -> Result<UpdatePhase, String> {
        let config = self.config();
        let base = &config.update.base_url;
        if let Run::Check {
            saved, automatic, ..
        } = &run
        {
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
        let target_channel = match &run {
            Run::Check { channel, .. } | Run::Install { channel, .. } => *channel,
        };
        let releases;
        let release = if let Run::Install {
            pending: Some(pending),
            ..
        } = &run
        {
            pending
        } else {
            releases = pled_harness_update::fetch_listing_for(client, base, target_channel).await?;
            let variant = pled_harness_update::own_variant(pled_harness_config::BUILD_VARIANT);
            let release =
                pled_harness_update::newest_for_channel(&releases, variant, target_channel);
            if let Run::Check {
                id,
                automatic,
                channel,
                mut saved,
            } = run
            {
                let latest = release
                    .map(|r| r.version.clone())
                    .or_else(|| dev_latest(&releases, variant, channel));
                saved.channel = channel;
                saved.record(now_secs(), latest);
                {
                    let state = self.update.lock();
                    if state.run_id != id || state.status.channel != channel {
                        // A newer check superseded this one (e.g. channel toggled in flight).
                        return Ok(UpdatePhase::Idle);
                    }
                }
                if let Err(err) = saved.save(&self.deps.paths.update_state_file()) {
                    log::warn!("cannot save the update check state: {err}");
                }
                let (can_auto, source) = installation();
                let config = self.config();
                let turns = self.running_work().turns;
                let mut state = self.update.lock();
                if state.run_id != id || state.status.channel != channel {
                    // User switched channel again while this check was in flight.
                    return Ok(UpdatePhase::Idle);
                }
                state.status.latest = saved.latest;
                state.status.target_channel = state.status.latest.as_ref().map(|_| channel);
                state.status.checked_at = saved.checked_at;
                state.status.can_auto = can_auto;
                state.status.source = source;
                let Some(release) =
                    release.filter(|_| can_auto && state.status.can_install_target())
                else {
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
        let channel_switch = pled_harness_update::CURRENT_CHANNEL != target_channel;
        if channel_switch {
            if release.version == pled_harness_update::CURRENT_VERSION {
                return Ok(UpdatePhase::Idle);
            }
        } else if !version_newer(&release.version, pled_harness_update::CURRENT_VERSION) {
            return Ok(UpdatePhase::Idle);
        }
        // Create a one-time safety backup of pled.db before leaving stable for nightly.
        if pled_harness_update::CURRENT_CHANNEL == UpdateChannel::Stable
            && target_channel == UpdateChannel::Nightly
        {
            backup_db_pre_nightly(self.deps.paths.db_file()).await;
        }
        let exe = pled_harness_update::replaceable_exe()?;
        let done =
            pled_harness_update::install_for_channel(client, base, target_channel, release, &exe)
                .await?;
        write_pending_marker(&self.deps.paths.state_dir, &done.version, target_channel);
        log::info!(
            "updated Pled Harness to {} ({target_channel}) at {}",
            done.version,
            done.path.display()
        );
        Ok(UpdatePhase::Installed {
            version: done.version,
        })
    }
}

enum Run {
    Check {
        id: u64,
        automatic: bool,
        channel: UpdateChannel,
        saved: CheckState,
    },
    Install {
        id: u64,
        channel: UpdateChannel,
        pending: Option<Release>,
    },
}

impl Run {
    fn id(&self) -> u64 {
        match self {
            Run::Check { id, .. } | Run::Install { id, .. } => *id,
        }
    }
}

async fn backup_db_pre_nightly(db_path: std::path::PathBuf) {
    if !db_path.is_file() {
        return;
    }
    let backup = db_path.with_file_name("pled.db.pre-nightly");
    if backup.exists() {
        return;
    }
    let backup_log = backup.clone();
    match tokio::task::spawn_blocking(move || {
        pled_harness_store::backup_sqlite_to(&db_path, &backup)
    })
    .await
    {
        Ok(Ok(())) => log::info!(
            "created pre-nightly database backup at {}",
            backup_log.display()
        ),
        Ok(Err(err)) => log::warn!("failed to create pre-nightly db backup: {err}"),
        Err(err) => log::warn!("pre-nightly db backup task failed: {err}"),
    }
}

fn write_pending_marker(state_dir: &std::path::Path, version: &str, channel: UpdateChannel) {
    let path = state_dir.join("update-pending.json");
    let body = serde_json::json!({
        "target_version": version,
        "channel": channel.as_str(),
    });
    let tmp = state_dir.join("update-pending.json.tmp");
    if std::fs::create_dir_all(state_dir).is_ok() && std::fs::write(&tmp, body.to_string()).is_ok()
    {
        let _ = std::fs::rename(&tmp, &path);
    }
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
fn dev_latest(releases: &[Release], variant: &str, channel: UpdateChannel) -> Option<String> {
    if variant != "dev" {
        return None;
    }
    FAMILY
        .iter()
        .filter_map(|v| pled_harness_update::newest_for_channel(releases, v, channel))
        .map(|r| r.version.clone())
        .max_by(|a, b| match channel {
            UpdateChannel::Stable => {
                pled_harness_types::parse_version(a).cmp(&pled_harness_types::parse_version(b))
            }
            UpdateChannel::Nightly => pled_harness_types::parse_nightly_version(a)
                .cmp(&pled_harness_types::parse_nightly_version(b)),
        })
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
            format!(
                "{reason}; {}",
                status
                    .source
                    .command_for(status.channel)
                    .unwrap_or_default()
            )
        }
    }
}
