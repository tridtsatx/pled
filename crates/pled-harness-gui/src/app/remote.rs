//! [`AppModel`] in a window that drives a paired host (see [`crate::remote`]): the first
//! session it opens, and the writes it keeps off this computer's disk.

use std::sync::Arc;
use std::time::Instant;

use gpui::Context;
use pled_harness_client::{Client, ClientError};
use pled_harness_config::Paths;
use pled_harness_i18n::t;
use pled_harness_types::{Attach, SessionMeta, ToastLevel};

use crate::GuiOptions;
use crate::composer::ComposerImage;
use crate::remote::{RemoteHost, gate};

use super::hooks::{GuiBg, GuiBgResponse};
use super::{AppModel, AppUpdate};

impl AppModel {
    /// The paired host this window drives; `None` for the local daemon.
    pub fn remote(&self) -> Option<&RemoteHost> {
        self.remote.as_ref()
    }

    /// A remote window started without a session id: a folder of this computer means nothing on
    /// the host, so the newest session there is looked up instead (and opened when it answers).
    /// `true` when that lookup was started in place of the initial attach.
    pub(super) fn find_remote_start(&mut self, client: &Arc<Client>) -> bool {
        if self.remote.is_none() || !matches!(self.pending_attach, Attach::Latest { .. }) {
            return false;
        }
        let client = Arc::clone(client);
        let tx = self.bg_tx.clone();
        self.rt_handle.spawn(async move {
            let result = client.list_sessions(1, None).await;
            let _ = tx.send(GuiBg::Frontend(GuiBgResponse::RemoteLatest { result }));
        });
        true
    }

    /// Opens the host's newest session; with none yet, asks for a folder on the host.
    pub(super) fn open_remote_latest(
        &mut self,
        result: Result<Vec<SessionMeta>, ClientError>,
        now: Instant,
        update: &mut AppUpdate,
    ) {
        let host = self.remote.as_ref().map_or("", RemoteHost::name).to_owned();
        match result.map(|sessions| sessions.into_iter().next()) {
            Ok(Some(meta)) => {
                self.project_root = meta.cwd.clone();
                self.core.cwd = meta.cwd;
                self.pending_attach = Attach::Resume { session: meta.id };
                self.begin_initial_attach();
            }
            Ok(None) => {
                self.core.push_toast(
                    ToastLevel::Info,
                    t!("shell-remote-no-sessions-title", host = &host),
                    Some(t!("shell-remote-no-sessions-body", host = &host)),
                    now,
                );
                update.pick_folder = true;
                update.toasts = true;
            }
            Err(error) => {
                self.core.push_toast(
                    ToastLevel::Error,
                    t!("shell-remote-list-failed-title", host = &host),
                    Some(error.to_string()),
                    now,
                );
                update.toasts = true;
            }
        }
        update.chrome = true;
    }

    /// In a remote window, a setting the host's daemon reads is not written to this computer's
    /// `config.toml` (it would change nothing there): a toast says so. `true` when refused.
    pub(crate) fn refuse_host_setting(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(host) = &self.remote else {
            return false;
        };
        if gate::is_local_setting(key) {
            return false;
        }
        let host = host.name().to_owned();
        self.core.push_toast(
            ToastLevel::Warn,
            t!("shell-remote-setting-unchanged-title"),
            Some(t!(
                "shell-remote-setting-unchanged-body",
                key = key,
                host = &host
            )),
            Instant::now(),
        );
        self.emit_update(
            AppUpdate {
                toasts: true,
                chrome: true,
                ..AppUpdate::default()
            },
            cx,
        );
        true
    }

    /// What a window opening a session from this window starts from, preserving `remote` so a
    /// remote window opens the chosen session against the same paired host.
    pub fn session_window_options(&self) -> GuiOptions {
        let mut opts = self.remote_window_options();
        opts.remote = self.remote.clone();
        opts
    }

    /// What a window for another host starts from (its `remote` is set once one is chosen):
    /// this computer's client paths and configuration, the host's newest session (see
    /// [`Self::find_remote_start`]).
    pub fn remote_window_options(&self) -> GuiOptions {
        let mut client = self.client_opts.clone();
        client.spawn_daemon = false;
        client.replace_outdated_daemon = false;
        GuiOptions {
            client,
            config: self.core.config.clone(),
            attach: Attach::Latest {
                cwd: self.project_root.clone(),
            },
            attach_overrides: Vec::new(),
            initial_prompt: None,
            cwd: self.project_root.clone(),
            app_version: self.core.app_version.clone(),
            remote: None,
            pair_code: None,
        }
    }
}

/// The paths a window works with: this computer's, or for a remote host its own directory
/// (cache, remembered model, history kept apart per host), made here since `Paths::ensure_dirs`
/// at start only made this computer's.
pub(super) fn window_paths(local: &Paths, remote: Option<&RemoteHost>) -> Paths {
    let Some(host) = remote else {
        return local.clone();
    };
    let paths = host.window_paths(local);
    for dir in [&paths.state_dir, &paths.cache_dir, &paths.data_dir] {
        if let Err(error) = std::fs::create_dir_all(dir) {
            log::warn!("cannot create {}: {error}", dir.display());
        }
    }
    paths
}

/// The images of a message for the daemon that will read them: a remote host cannot open a
/// path on this computer, so its images go via upload (every composer image holds its bytes;
/// one without is dropped with a warning by `plan_images`).
pub fn images_for_host(images: Vec<ComposerImage>, remote: bool) -> Vec<ComposerImage> {
    if !remote {
        return images;
    }
    images
        .into_iter()
        .map(|image| ComposerImage {
            path: None,
            ..image
        })
        .collect()
}

#[cfg(test)]
#[path = "remote_tests.rs"]
mod remote_tests;
