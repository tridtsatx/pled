//! Context a host puts into the composer: a file chip, or selected text as a fenced block.

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use crate::composer::chips::AttachmentList;
use crate::composer::{AttachRejection, Composer, ComposerFile, ComposerImage};

/// Selected text longer than this is cut (it goes into the model's context).
pub const MAX_SELECTION_BYTES: usize = 64 * 1024;

/// Something the host adds to the composer of a panel
/// ([`HarnessPanel::add_attachment`](super::HarnessPanel::add_attachment)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attachment {
    /// A file or folder: a removable chip above the draft, read by the agent itself (an image
    /// is attached as an image).
    Path(PathBuf),
    /// Text selected in the host (an editor selection, a terminal excerpt): written into the
    /// draft at the caret as a fenced block headed by where it came from, so it can be edited
    /// before sending. Cut at [`MAX_SELECTION_BYTES`].
    Selection {
        /// The file the text is from, when it is from one.
        path: Option<PathBuf>,
        /// Its 1-based, inclusive line range in that file.
        lines: Option<RangeInclusive<u32>>,
        text: String,
    },
}

/// [`selection_block`] with `path` shown relative to `cwd` when it is inside it.
pub(crate) fn block_in(
    cwd: &Path,
    path: Option<&Path>,
    lines: Option<&RangeInclusive<u32>>,
    text: &str,
) -> String {
    let shown = path.map(|path| path.strip_prefix(cwd).unwrap_or(path));
    selection_block(shown, lines, text)
}

/// The message, images and files that send `attachment` on its own, with `message` as the
/// instruction: a path is attached as a file or folder (an image as an image), a selection
/// is a fenced block after the message. `Err` explains why a path cannot be attached
/// (missing/unreadable, or in a remote window where `local_files` is `false`, a folder or
/// an oversized file).
pub(crate) fn submission(
    attachment: &Attachment,
    message: &str,
    cwd: &Path,
    local_files: bool,
) -> Result<(String, Vec<ComposerImage>, Vec<ComposerFile>), AttachRejection> {
    match attachment {
        Attachment::Path(path) => {
            let mut chips = AttachmentList::new();
            if Composer::push_validated_path(&mut chips, path, local_files)?.is_none() {
                return Err(AttachRejection::Unreadable {
                    name: path.display().to_string(),
                });
            }
            Ok(chips.compose_submit_payload(message))
        }
        Attachment::Selection { path, lines, text } => {
            let block = block_in(cwd, path.as_deref(), lines.as_ref(), text);
            let text = format!("{}\n\n{block}", message.trim());
            Ok((text.trim().to_owned(), Vec::new(), Vec::new()))
        }
    }
}

/// The draft text for a selection: `path:start-end`, then the text in a code fence that is
/// longer than any run of backticks inside it, then a blank line to keep typing on.
pub(crate) fn selection_block(
    path: Option<&Path>,
    lines: Option<&RangeInclusive<u32>>,
    text: &str,
) -> String {
    let (text, cut) = cap(text);
    let fence = "`".repeat(longest_backtick_run(text).max(2) + 1);
    let language = path
        .and_then(|path| path.extension())
        .and_then(|ext| ext.to_str())
        .unwrap_or_default();
    let mut block = String::new();
    if let Some(path) = path {
        block.push_str(&path.display().to_string());
        if let Some(lines) = lines {
            let (start, end) = (lines.start(), lines.end());
            if start == end {
                block.push_str(&format!(":{start}"));
            } else {
                block.push_str(&format!(":{start}-{end}"));
            }
        }
        block.push('\n');
    }
    block.push_str(&format!("{fence}{language}\n{text}"));
    if !text.ends_with('\n') {
        block.push('\n');
    }
    if cut {
        block.push_str("… (selection cut)\n");
    }
    block.push_str(&format!("{fence}\n\n"));
    block
}

/// `text` cut to [`MAX_SELECTION_BYTES`] on a char boundary, and whether it was cut.
fn cap(text: &str) -> (&str, bool) {
    if text.len() <= MAX_SELECTION_BYTES {
        return (text, false);
    }
    let end = (0..=MAX_SELECTION_BYTES)
        .rev()
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(0);
    (&text[..end], true)
}

fn longest_backtick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

#[cfg(test)]
#[path = "attachment_tests.rs"]
mod attachment_tests;
