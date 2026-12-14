//! Files and folders a user attaches to a message.
//!
//! The daemon resolves each one to a [`FileRef`] — path, name, size, type — that the model
//! reads as one `<attachment …/>` line, and remembers the canonical path in the session:
//! attaching is the user's consent, so the read-only tools take that path (a folder: all
//! below it) without the secret-file prompt, wherever it lies. Nothing is copied and no
//! content is inlined; a remote client's file arrives as an upload (`crate::uploads`) and the
//! reference points at the stored copy.
//!
//! * Allowlist: `SessionMeta::attached`, canonical paths, at most [`MAX_ATTACHED_PATHS`]
//!   (the oldest are forgotten first). Owner: the session; stored with it (`meta_json`), so a
//!   resume keeps it. Writes and `bash` never consult it.

use std::io::Read;
use std::path::{Path, PathBuf};

use pled_harness_types::{
    FileAttachment, FileKind, FileRef, MAX_ATTACHED_PATHS, MAX_FILES_PER_MESSAGE, path_in_roots,
};

use crate::CoreError;
use crate::path_read::Caller;
use crate::session::Session;
use crate::uploads::{UploadStore, touch};

#[cfg(test)]
#[path = "attached_tests.rs"]
mod attached_tests;

/// Bytes looked at to tell text from binary: what `read` looks at too.
const SNIFF_BYTES: usize = 8192;

/// One attachment, resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Attached {
    /// What the message records and the model reads.
    pub file: FileRef,
    /// The canonical path the session will allow.
    pub root: String,
}

/// Resolves `files` for a message of a session working in `cwd`. A paired device may attach
/// only what it uploaded: a path of its own computer means nothing here.
pub(crate) async fn resolve(
    files: Vec<FileAttachment>,
    cwd: PathBuf,
    uploads: UploadStore,
    caller: Caller,
) -> Result<Vec<Attached>, CoreError> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    if files.len() > MAX_FILES_PER_MESSAGE {
        return Err(CoreError::Invalid(format!(
            "at most {MAX_FILES_PER_MESSAGE} files per message"
        )));
    }
    if caller == Caller::Remote
        && files
            .iter()
            .any(|file| matches!(file, FileAttachment::Path { .. }))
    {
        return Err(CoreError::Invalid(
            "a remote client attaches files by uploading them first".to_owned(),
        ));
    }
    tokio::task::spawn_blocking(move || {
        files
            .iter()
            .map(|file| resolve_one(file, &cwd, &uploads))
            .collect()
    })
    .await
    .map_err(|e| CoreError::Invalid(format!("attach task failed: {e}")))?
}

fn resolve_one(
    file: &FileAttachment,
    cwd: &Path,
    uploads: &UploadStore,
) -> Result<Attached, CoreError> {
    match file {
        FileAttachment::Path { path } => describe(Path::new(path), cwd),
        FileAttachment::Upload { hash, name } => {
            let stored = uploads.path_of(hash, name).ok_or_else(|| {
                CoreError::Invalid(format!(
                    "{name} is not stored on this host (an upload is dropped to stay within the \
                     upload limit); attach it again"
                ))
            })?;
            // Used again: it is the last file the store lets go of.
            touch(&stored);
            describe(&stored, cwd)
        }
    }
}

/// The reference for the file or folder at `path` (relative ones against `cwd`).
fn describe(path: &Path, cwd: &Path) -> Result<Attached, CoreError> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    let cannot =
        |why: String| CoreError::Invalid(format!("cannot attach {}: {why}", abs.display()));
    let meta = std::fs::metadata(&abs).map_err(|e| cannot(e.to_string()))?;
    let name = abs
        .file_name()
        .and_then(|name| name.to_str())
        .map_or_else(|| abs.display().to_string(), str::to_owned);
    let (kind, size) = if meta.is_dir() {
        (FileKind::Dir, 0)
    } else if meta.is_file() {
        let kind = match FileKind::from_name(&name) {
            Some(kind) => kind,
            None => sniff(&abs).map_err(|e| cannot(e.to_string()))?,
        };
        (kind, meta.len())
    } else {
        return Err(cannot("not a regular file or folder".to_owned()));
    };
    Ok(Attached {
        file: FileRef {
            path: abs.to_string_lossy().into_owned(),
            name,
            size,
            kind,
        },
        root: pled_harness_tools::canonicalize_best_effort(&abs)
            .to_string_lossy()
            .into_owned(),
    })
}

/// Text or binary: a NUL in the first [`SNIFF_BYTES`] makes it binary, as `read` judges it.
fn sniff(path: &Path) -> std::io::Result<FileKind> {
    let mut buf = vec![0u8; SNIFF_BYTES];
    let mut file = std::fs::File::open(path)?;
    let mut filled = 0;
    while filled < buf.len() {
        let read = file.read(&mut buf[filled..])?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    Ok(if buf[..filled].contains(&0) {
        FileKind::Binary
    } else {
        FileKind::Text
    })
}

/// `roots` as the newest entries of `known` (one that is there already moves up), the oldest
/// dropped past [`MAX_ATTACHED_PATHS`].
fn remember(known: &mut Vec<String>, roots: impl IntoIterator<Item = String>) {
    for root in roots {
        known.retain(|old| *old != root);
        known.push(root);
    }
    let excess = known.len().saturating_sub(MAX_ATTACHED_PATHS);
    drop(known.drain(..excess));
}

impl Session {
    /// Remembers `roots` as attached: the read-only tools take them (a folder: everything
    /// below) without the secret-file prompt for the rest of the session and after a resume.
    /// The newest [`MAX_ATTACHED_PATHS`] are kept.
    pub(crate) fn allow_attached(&self, roots: impl IntoIterator<Item = String>) {
        let mut meta = self.meta.write().unwrap_or_else(|p| p.into_inner());
        remember(&mut meta.attached, roots);
    }

    /// Whether `path` is an attached file, or inside an attached folder (symlinks resolved).
    pub fn path_attached(&self, path: &Path) -> bool {
        let meta = self.meta.read().unwrap_or_else(|p| p.into_inner());
        if meta.attached.is_empty() {
            return false;
        }
        let real = pled_harness_tools::canonicalize_best_effort(path);
        path_in_roots(&real, &meta.attached, cfg!(windows))
    }
}
