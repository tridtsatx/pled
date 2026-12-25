//! Drag-and-drop and file-picker import of Pled setup `.toml` files on [`Shell`].

use std::path::PathBuf;

use gpui::{AppContext, Context, ExternalPaths, PathPromptOptions, Window};
use pled_harness_i18n::t;
use pled_harness_setup::{Bundle, DetectedSetup};
use pled_harness_types::ToastLevel;

use super::root::Shell;
use super::setup_passphrase_dialog::{SetupPassphraseDialog, SetupPassphraseEvent};

impl Shell {
    /// Handles files dropped onto the root shell window outside the composer card.
    pub(super) fn handle_root_external_paths_drop(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(setup_path) = paths
            .paths()
            .iter()
            .find(|p| pled_harness_setup::is_setup_file_candidate(p))
            .cloned()
        {
            self.import_setup_from_path(setup_path, false, window, cx);
        }
    }

    /// Opens the system file picker to choose a setup `.toml` file and auto-apply it.
    pub(super) fn prompt_import_setup_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.app.read(cx).remote().is_some() {
            self.toast_setup_remote(cx);
            return;
        }
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("shell-setup-import-dialog-title").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = receiver.await else {
                return;
            };
            let Some(path) = paths.pop() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.import_setup_from_path(path, true, window, cx);
            });
        })
        .detach();
    }

    /// Reads, validates, and auto-applies a setup `.toml` file (or opens the passphrase dialog
    /// if it is age-encrypted).
    pub(super) fn import_setup_from_path(
        &mut self,
        path: PathBuf,
        explicit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app.read(cx).remote().is_some() {
            self.toast_setup_remote(cx);
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let detected = cx
                .background_spawn(async move { pled_harness_setup::detect_setup_file(&path) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match detected {
                Ok(Some(DetectedSetup::Plain(bundle))) => {
                    this.app
                        .update(cx, |app, cx| app.apply_setup_bundle(bundle, cx));
                }
                Ok(Some(DetectedSetup::Encrypted(armor))) => {
                    this.open_setup_passphrase_dialog(armor, window, cx);
                }
                Ok(None) => {
                    if explicit {
                        this.app.update(cx, |app, cx| {
                            app.show_toast(
                                ToastLevel::Warn,
                                &t!("shell-setup-import-not-setup"),
                                cx,
                            );
                        });
                    }
                }
                Err(err) => {
                    this.toast_error(&t!("shell-setup-import-failed"), Some(err.to_string()), cx);
                }
            });
        })
        .detach();
    }

    fn toast_setup_remote(&mut self, cx: &mut Context<Self>) {
        self.app.update(cx, |app, cx| {
            app.show_toast(ToastLevel::Warn, &t!("shell-setup-import-remote"), cx);
        });
    }

    fn open_setup_passphrase_dialog(
        &mut self,
        armor: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialog = cx.new(|cx| SetupPassphraseDialog::new(armor, window, cx));
        let sub = cx.subscribe_in(
            &dialog,
            window,
            |this, _, event: &SetupPassphraseEvent, window, cx| match event {
                SetupPassphraseEvent::Cancel => this.close_setup_passphrase_dialog(window, cx),
                SetupPassphraseEvent::Submit { armor, passphrase } => {
                    this.decrypt_and_apply_setup(armor.clone(), passphrase.clone(), window, cx);
                }
            },
        );
        self.setup_dialog = Some(dialog);
        self.setup_dialog_sub = Some(sub);
        cx.notify();
    }

    pub(super) fn close_setup_passphrase_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.setup_dialog = None;
        self.setup_dialog_sub = None;
        if self.active_view == super::layout::ActiveView::Chat && self.first_run.is_none() {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    fn decrypt_and_apply_setup(
        &mut self,
        armor: String,
        passphrase: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let plain = pled_harness_setup::decrypt(&armor, &passphrase)?;
                    Bundle::parse(&plain)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(bundle) => {
                    this.close_setup_passphrase_dialog(window, cx);
                    this.app
                        .update(cx, |app, cx| app.apply_setup_bundle(bundle, cx));
                }
                Err(err) => {
                    if let Some(dialog) = &this.setup_dialog {
                        dialog.update(cx, |d, cx| d.set_error(err.to_string(), cx));
                    }
                }
            });
        })
        .detach();
    }
}
