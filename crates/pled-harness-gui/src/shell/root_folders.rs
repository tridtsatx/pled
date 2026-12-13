//! Choosing a folder for a new session: the built-in picker (this computer's disk, or a remote
//! host's recent folders) or the platform's folder dialog.

use gpui::prelude::*;
use gpui::{Context, PathPromptOptions, Window};
use pled_harness_i18n::t;
use pled_harness_types::ToastLevel;
use pled_harness_types::config::FolderPicker as FolderPickerKind;

use crate::app::AppUpdate;
use crate::overlays::folder_picker::{FolderPicker, FolderPickerEvent, FolderSource};

use super::keymap::OpenFolder;
use super::overlays::ActiveOverlay;
use super::root::Shell;

impl Shell {
    pub(super) fn on_open_folder(
        &mut self,
        _: &OpenFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.browse_folder(window, cx);
    }

    /// Folder picker (`ui.folder_picker`): the chosen directory becomes a new session's
    /// project (during first run, the folder the first session will start in).
    pub(super) fn browse_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The system dialog shows this computer's disk; a remote host's folders are typed.
        if self.app.read(cx).remote().is_some() {
            self.open_folder_picker(window, cx);
            return;
        }
        match self.app.read(cx).core.config.ui.folder_picker {
            FolderPickerKind::Builtin => self.open_folder_picker(window, cx),
            FolderPickerKind::System => self.browse_folder_native(window, cx),
        }
    }

    /// The in-app path picker, starting in the current session folder.
    fn open_folder_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.overlay, Some(ActiveOverlay::FolderPicker(_))) {
            self.close_overlay(window, cx);
            return;
        }
        let prior = self.capture_pre_overlay_focus(window, cx);
        let (start, source) = {
            let app = self.app.read(cx);
            let source = match app.remote() {
                None => FolderSource::Disk,
                Some(host) => FolderSource::Host {
                    name: host.name().to_owned(),
                    recent: app
                        .core
                        .sessions
                        .iter()
                        .map(|meta| meta.cwd.clone())
                        .collect(),
                },
            };
            (app.core.cwd(), source)
        };
        let picker = cx.new(|cx| FolderPicker::new(start, source, window, cx));
        let sub = cx.subscribe_in(
            &picker,
            window,
            |this, _, ev: &FolderPickerEvent, window, cx| match ev {
                // `new_session_in` closes the overlay itself (after validating the folder).
                FolderPickerEvent::Open(dir) => this.new_session_in(Some(dir.clone()), window, cx),
                FolderPickerEvent::Closed => this.close_overlay(window, cx),
            },
        );
        self.set_overlay(ActiveOverlay::FolderPicker(picker), Some(sub), prior, cx);
    }

    /// The platform's native folder dialog (`ui.folder_picker = "system"`).
    fn browse_folder_native(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("shell-folder-dialog-prompt").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = match picker.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                // Dismissed: nothing to do.
                Ok(Ok(None)) | Err(_) => None,
                Ok(Err(err)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.app.update(cx, |app, cx| {
                            app.core.push_toast(
                                ToastLevel::Error,
                                t!("shell-toast-folder-dialog-failed"),
                                Some(err.to_string()),
                                std::time::Instant::now(),
                            );
                            cx.emit(AppUpdate {
                                toasts: true,
                                chrome: true,
                                ..AppUpdate::default()
                            });
                            cx.notify();
                        });
                    });
                    None
                }
            };
            if let Some(dir) = picked {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.new_session_in(Some(dir), window, cx);
                });
            }
        })
        .detach();
    }
}
