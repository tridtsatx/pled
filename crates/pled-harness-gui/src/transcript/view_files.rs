//! Files of sent user messages in [`TranscriptView`]: the chip row, and a click on a chip
//! opening the file with the system's viewer when the files are on this computer.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{AnyElement, Context};
use pled_harness_types::FileRef;

use crate::files::attach_chip::{OnOpenFile, render_file_row};
use crate::theme::ActiveTheme as _;

use super::view::TranscriptView;

impl TranscriptView {
    /// The chips of message `cell_id`. A remote host's files are not on this computer, so
    /// there the chips only show what was attached and a click opens nothing.
    pub(super) fn render_user_files(
        &self,
        cell_id: u64,
        files: &[FileRef],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on_open: Option<OnOpenFile> = (!self.remote).then(|| {
            let paths: Vec<PathBuf> = files.iter().map(|file| PathBuf::from(&file.path)).collect();
            let open: OnOpenFile = Rc::new(move |index, _window, cx| {
                if let Some(path) = paths.get(index) {
                    cx.open_with_system(path);
                }
            });
            open
        });
        render_file_row(cell_id, files, on_open, cx.theme())
    }
}
