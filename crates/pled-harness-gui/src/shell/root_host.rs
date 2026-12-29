//! Shell side of what a host can ask of an embedded panel: opening links, adding context.

use std::path::Path;

use gpui::{Context, Window};
use pled_harness_config::registry::SettingsTab;
use pled_harness_i18n::t;
use pled_harness_types::ToastLevel;

use crate::app::AppUpdate;
use crate::embed::{Attachment, FileTarget, HostCall, block_in, file_link, submission};
use crate::files::links::{FileKind, file_kind, file_target};

use super::layout::RailDetail;

use super::root::Shell;

impl Shell {
    /// A link in the conversation was clicked: a file (a `pled://` link, a path, a `file://`
    /// URL) opens in Pled ([`Self::open_file_link`]); everything else opens as a URL.
    pub(crate) fn open_link(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(host) = self.hosting.host()
            && self.app.read(cx).remote().is_none()
            && let Some(target) = file_link(url, &self.app.read(cx).core.cwd())
        {
            host.open_file(target, window, cx);
            return;
        }
        if let Some(path) = file_target(url) {
            self.open_file_link(path, window, cx);
            return;
        }
        let remote = self
            .app
            .read(cx)
            .remote()
            .map(|host| host.name().to_owned());
        if let Some(host) = remote
            && !crate::remote::gate::opens_here(url)
        {
            self.toast_error(
                &t!("shell-remote-link-not-opened"),
                Some(t!(
                    "shell-remote-link-on-host",
                    target = url.trim(),
                    host = host
                )),
                cx,
            );
            return;
        }
        cx.open_url(url);
    }

    /// Images open in the lightbox; everything else opens read-only in the rail.
    /// Only the local image loader needs a path resolved on this machine.
    fn open_file_link(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if file_kind(&path) == FileKind::Image {
            let app = self.app.read(cx);
            let path = if app.remote().is_some() {
                path
            } else {
                let cwd = app.core.cwd();
                let full = match path.strip_prefix("~/") {
                    Some(rest) => std::env::home_dir().unwrap_or(cwd).join(rest),
                    None => pled_harness_types::resolve_model_path(&cwd, &path, cfg!(windows)),
                };
                full.to_string_lossy().into_owned()
            };
            self.transcript.update(cx, |view, cx| {
                view.open_file_image(path, &self.app, window, cx)
            });
            return;
        }
        self.rail_pref = true;
        self.open_rail_detail(RailDetail::File(path), window, cx);
    }

    /// Opens a local file path requested by the transcript (a sent file chip or PDF/Office
    /// `Open`): hands it to [`crate::embed::EmbedHost::open_file`] when embedded, or to the
    /// system viewer when standalone.
    pub(crate) fn open_abs_file(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app.read(cx).remote().is_some() {
            return;
        }
        if let Some(host) = self.hosting.host().cloned() {
            host.open_file(
                FileTarget {
                    path: path.to_path_buf(),
                    line: None,
                },
                window,
                cx,
            );
            return;
        }
        cx.open_with_system(path);
    }

    /// The app model behind the shell.
    #[cfg(test)]
    pub(crate) fn app(&self) -> &gpui::Entity<crate::app::AppModel> {
        &self.app
    }

    /// The transcript view behind the shell.
    #[cfg(test)]
    pub(crate) fn transcript(&self) -> &gpui::Entity<crate::transcript::TranscriptView> {
        &self.transcript
    }

    /// The composer's draft text.
    #[cfg(test)]
    pub(crate) fn composer_text(&self, cx: &gpui::App) -> String {
        self.composer.read(cx).text().to_owned()
    }

    /// Runs one call the host made on its panel.
    pub(crate) fn host_call(
        &mut self,
        call: HostCall,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match call {
            HostCall::Attach(attachment) => self.add_attachment(attachment, window, cx),
            HostCall::Submit {
                attachment,
                message,
            } => self.submit_attachment(attachment, &message, cx),
            HostCall::NewSession => {
                let root = self.app.read(cx).project_root().to_path_buf();
                self.new_session_in(Some(root), window, cx);
            }
            HostCall::ProjectRoot(root) => {
                self.app
                    .update(cx, |app, cx| app.set_project_root(root, cx));
            }
            HostCall::OpenSettings => {
                self.open_settings(SettingsTab::Appearance, window, cx);
            }
        }
    }

    /// An error toast (and the chrome refresh that shows it).
    pub(super) fn toast_error(
        &mut self,
        title: &str,
        detail: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.app.update(cx, |app, cx| {
            app.core.push_toast(
                ToastLevel::Error,
                title.to_owned(),
                detail,
                std::time::Instant::now(),
            );
            cx.emit(AppUpdate {
                toasts: true,
                chrome: true,
                ..AppUpdate::default()
            });
            cx.notify();
        });
    }

    /// Adds context the host handed over to the composer.
    pub(crate) fn add_attachment(
        &mut self,
        attachment: Attachment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match attachment {
            Attachment::Path(path) => {
                let outcome = self
                    .composer
                    .update(cx, |composer, cx| composer.attach_path_chip(&path, cx));
                match outcome {
                    Ok(true) => {}
                    Ok(false) => {
                        self.toast_error(
                            &t!("shell-attach-failed"),
                            Some(path.display().to_string()),
                            cx,
                        );
                    }
                    // `ComposerEvent::AttachRejected` already toasted the specific reason.
                    Err(_) => {}
                }
            }
            Attachment::Selection { path, lines, text } => {
                let cwd = self.app.read(cx).core.cwd();
                let block = block_in(&cwd, path.as_deref(), lines.as_ref(), &text);
                self.composer
                    .update(cx, |composer, cx| composer.insert_text(&block, cx));
            }
        }
        self.focus_composer(window, cx);
    }

    /// Sends what the host handed over as a message of its own; the draft is not touched. Busy
    /// agent: the message queues like one the user typed ([`AppModel::submit_prompt`]).
    pub(crate) fn submit_attachment(
        &mut self,
        attachment: Attachment,
        message: &str,
        cx: &mut Context<Self>,
    ) {
        let (connected, onboarding) = {
            let app = self.app.read(cx);
            (app.client.is_some(), app.awaiting_model())
        };
        if !connected || onboarding {
            let why = if connected {
                t!("shell-attach-choose-model")
            } else {
                t!("shell-attach-not-connected")
            };
            self.toast_error(&t!("shell-attach-not-sent"), Some(why), cx);
            return;
        }
        let (cwd, local_files) = {
            let app = self.app.read(cx);
            (app.core.cwd(), app.remote().is_none())
        };
        let (text, images, files) = match submission(&attachment, message, &cwd, local_files) {
            Ok(sent) => sent,
            Err(rejection) => {
                self.toast_error(&t!("shell-attach-failed"), Some(rejection.message()), cx);
                return;
            }
        };
        self.app.update(cx, |app, cx| {
            let steer = app.core.session.turn_active;
            app.submit_prompt_with_files(text, images, files, steer, cx);
        });
    }
}
