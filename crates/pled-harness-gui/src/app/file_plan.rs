//! Which of a message's files go as they are and which a remote host has to be sent first.

use std::path::PathBuf;

use pled_harness_types::FileAttachment;

use crate::composer::ComposerFile;

#[cfg(test)]
#[path = "file_plan_tests.rs"]
mod file_plan_tests;

/// One file of a message, in the order the user attached them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileSlot {
    /// Goes into the message as it is.
    Ready(FileAttachment),
    /// A file on this computer the remote host does not hold yet.
    Upload(PathBuf),
}

/// `files` as slots. The daemon of this computer reads a path itself; a remote host cannot,
/// so a file is `Upload` there unless it was already sent (a queued message taken back into
/// the draft), and a chip with neither a path nor an upload has nothing to attach.
pub fn plan_files(files: Vec<ComposerFile>, remote: bool) -> Vec<FileSlot> {
    files
        .into_iter()
        .filter_map(|file| match (file.uploaded, file.path) {
            (Some(hash), _) => Some(FileSlot::Ready(FileAttachment::Upload {
                hash,
                name: file.name,
            })),
            (None, Some(path)) if remote => Some(FileSlot::Upload(path)),
            (None, Some(path)) => Some(FileSlot::Ready(FileAttachment::Path {
                path: path.to_string_lossy().into_owned(),
            })),
            (None, None) => None,
        })
        .collect()
}

/// The attachments when no slot needs an upload.
pub fn ready_files(slots: &[FileSlot]) -> Option<Vec<FileAttachment>> {
    slots
        .iter()
        .map(|slot| match slot {
            FileSlot::Ready(file) => Some(file.clone()),
            FileSlot::Upload(_) => None,
        })
        .collect()
}
