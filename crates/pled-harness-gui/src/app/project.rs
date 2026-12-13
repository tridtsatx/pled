//! The project the host (or the launch directory) says this app works in.

use std::path::{Path, PathBuf};

use gpui::Context;
use pled_harness_app::action::Action;
use pled_harness_types::Attach;

use super::{AppModel, AppUpdate};

impl AppModel {
    /// The project root the app was started in, or the host last moved it to; where
    /// "new session" starts. (The attached session's own folder can differ: the user may open a
    /// session of another project from the sidebar.)
    pub fn project_root(&self) -> &Path {
        &self.project_root
    }

    /// Moves the project to `root`: its latest session is attached (a new one when there is
    /// none). Before the daemon connection is up the first attach is retargeted instead; while
    /// onboarding only the folder the first session will start in changes. `root` as it is
    /// already: nothing.
    pub fn set_project_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if root == self.project_root {
            return;
        }
        self.project_root = root.clone();
        self.core.cwd = root.clone();
        let attach = Attach::Latest { cwd: root.clone() };
        if self.client.is_none() {
            self.pending_attach = attach;
            return;
        }
        if let Some(onboarding) = &mut self.core.onboarding {
            // The refused attach is retried with a model: let it name the new folder.
            if let Attach::New { cwd, .. } | Attach::Latest { cwd } = onboarding {
                *cwd = root;
            }
            return;
        }
        let mut update = AppUpdate::default();
        if self.clear_toasts() {
            update.toasts = true;
        }
        self.dispatch_ui_action_into(Action::SwitchSession { attach }, &mut update);
        if !update.is_empty() {
            cx.emit(update);
            cx.notify();
        }
    }

    /// Finishes onboarding without a provider. The daemon opens no session without a model, so
    /// the first-run screen gives way to the shell's no-model state; the model the user picks
    /// later starts the first session in `folder`.
    pub fn skip_onboarding(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.project_root = folder.clone();
        self.core.cwd = folder.clone();
        if let Some(Attach::New { cwd, .. } | Attach::Latest { cwd }) = &mut self.core.onboarding {
            *cwd = folder;
        }
        self.onboarding_skipped = true;
        self.persist_onboarding_skipped();
        cx.emit(AppUpdate {
            chrome: true,
            ..AppUpdate::default()
        });
        cx.notify();
    }
}
