//! Files of sent user messages in [`TranscriptView`]: the chip row, and a click on a chip
//! asking the host to open the file when it is on this computer (a file a paired device
//! uploaded is only shown in its folder, never opened).

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{AnyElement, Context};
use pled_harness_types::FileRef;

use crate::files::attach_chip::{ChipClick, OnOpenFile, click_of, render_file_row};
use crate::theme::ActiveTheme as _;

use super::view::{TranscriptView, TranscriptViewEvent};

impl TranscriptView {
    /// Decides what clicking a sent user file chip does against this view's configured
    /// `uploads_dir`.
    pub(crate) fn user_file_click(&self, path: &Path) -> ChipClick {
        click_of(path, &self.uploads_dir)
    }

    /// Click handler for the sent files of a user message; `None` in a remote window where
    /// the host's files are not on this computer.
    pub(crate) fn user_file_on_open(
        &self,
        files: &[FileRef],
        cx: &Context<Self>,
    ) -> Option<OnOpenFile> {
        (!self.remote).then(|| {
            let weak = cx.weak_entity();
            let paths: Vec<PathBuf> = files.iter().map(|file| PathBuf::from(&file.path)).collect();
            let open: OnOpenFile = Rc::new(move |index, _window, cx| {
                let Some(path) = paths.get(index) else {
                    return;
                };
                if let Some(view) = weak.upgrade() {
                    let action = view.read(cx).user_file_click(path);
                    match action {
                        ChipClick::Open => {
                            let target = path.clone();
                            view.update(cx, |_, cx| {
                                cx.emit(TranscriptViewEvent::OpenFile(target));
                            });
                        }
                        ChipClick::Reveal => cx.reveal_path(path),
                    }
                }
            });
            open
        })
    }

    /// The chips of message `cell_id`. A remote host's files are not on this computer, so
    /// there the chips only show what was attached and a click opens nothing.
    pub(super) fn render_user_files(
        &self,
        cell_id: u64,
        files: &[FileRef],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on_open = self.user_file_on_open(files, cx);
        render_file_row(cell_id, files, on_open, cx.theme())
    }
}

#[cfg(test)]
#[path = "view_files_tests.rs"]
mod view_files_tests;
