//! Files of sent user messages in [`TranscriptView`]: the chip row, and a click on a chip
//! opening the file with the system's viewer when the files are on this computer (a file a
//! paired device uploaded is only shown in its folder, never opened).

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{AnyElement, Context};
use pled_harness_types::FileRef;

use crate::files::attach_chip::{ChipClick, OnOpenFile, click_of, render_file_row};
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
                let Some(path) = paths.get(index) else {
                    return;
                };
                // Looked up on the click, not on every draw of the row.
                let uploads = pled_harness_config::Paths::discover().uploads_dir();
                match click_of(path, &uploads) {
                    ChipClick::Open => cx.open_with_system(path),
                    ChipClick::Reveal => cx.reveal_path(path),
                }
            });
            open
        });
        render_file_row(cell_id, files, on_open, cx.theme())
    }
}
