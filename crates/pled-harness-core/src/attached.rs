//! Files and folders a user attaches to a message.
//!
//! The daemon resolves each one to a [`FileRef`] — resolved path, name, size, type — that the
//! model reads as one `<attachment …/>` line. Nothing is copied and no content is inlined; a
//! remote client's file arrives as an upload (`crate::uploads`) and the reference points at
//! the stored copy.
//!
//! What attaching a *file* adds is one thing: the main agent's `read` and `grep` of exactly
//! that file no longer raise the secret-file prompt (the host still applies deny rules and
//! Plan mode, and Pled's own credential files and `/proc` always ask). A folder grants nothing
//! beyond what reading already allows.
//!
//! * Allowlist: `SessionMeta::attached`, canonical paths of files, at most
//!   [`MAX_ATTACHED_PATHS`] (the oldest are forgotten first). Owner: the session; written only
//!   when a message with the file is admitted (`submit_user_message_inner`), stored with the
//!   session (`meta_json`) so a resume keeps it. Writes and `bash` never consult it.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use pled_harness_types::{
    FileAttachment, FileKind, FileRef, MAX_ATTACHED_PATHS, MAX_FILES_PER_MESSAGE,
    MAX_UPLOAD_MESSAGE_BYTES, path_is_one_of,
};

use crate::CoreError;
use crate::path_read::Caller;
use crate::session::Session;
use crate::uploads::{UploadStore, display_name, touch};

#[cfg(test)]
#[path = "attached_tests.rs"]
mod attached_tests;

/// Bytes looked at to tell text from binary: what `read` looks at too.
const SNIFF_BYTES: u64 = 8192;

/// Resolves `files` for a message of a session working in `cwd`. A paired device may attach
/// only what it uploaded: a path of its own computer means nothing here.
pub(crate) async fn resolve(
    files: Vec<FileAttachment>,
    cwd: PathBuf,
    uploads: UploadStore,
    caller: Caller,
) -> Result<Vec<FileRef>, CoreError> {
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
    let store = uploads.clone();
    let resolved: Vec<(FileRef, bool)> = uploads
        .blocking(move || {
            files
                .iter()
                .map(|file| resolve_one(file, &cwd, &store))
                .collect::<Result<Vec<_>, _>>()
        })
        .await
        .map_err(|e| CoreError::Invalid(format!("attach task failed: {e}")))??;
    let uploaded: u64 = resolved
        .iter()
        .filter(|(_, from_upload)| *from_upload)
        .map(|(file, _)| file.size)
        .sum();
    if uploaded > MAX_UPLOAD_MESSAGE_BYTES {
        return Err(CoreError::Invalid(format!(
            "the uploaded files of one message add up to at most {} MiB (this one has {} MiB): \
             attach fewer files",
            MAX_UPLOAD_MESSAGE_BYTES / (1024 * 1024),
            uploaded.div_ceil(1024 * 1024)
        )));
    }
    Ok(resolved.into_iter().map(|(file, _)| file).collect())
}

/// The reference for one attachment, and whether it is an uploaded copy.
fn resolve_one(
    file: &FileAttachment,
    cwd: &Path,
    uploads: &UploadStore,
) -> Result<(FileRef, bool), CoreError> {
    match file {
        FileAttachment::Path { path } => Ok((describe(Path::new(path), cwd, None)?, false)),
        FileAttachment::Upload { hash, name } => {
            let stored = uploads.path_of(hash, name).ok_or_else(|| {
                CoreError::Invalid(format!(
                    "{} is not stored on this host (an upload is dropped to stay within the \
                     upload limit); attach it again",
                    display_name(name)
                ))
            })?;
            // Used again: it is the last file the store lets go of.
            touch(&stored);
            Ok((describe(&stored, cwd, Some(display_name(name)))?, true))
        }
    }
}

/// The reference for the file or folder at `path` (relative ones against `cwd`), as it
/// resolves: a symlink shows as what it points to, because that is what will be read. `name`
/// replaces the file's own name (an upload's sender-given name).
fn describe(path: &Path, cwd: &Path, name: Option<String>) -> Result<FileRef, CoreError> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    let cannot =
        |why: String| CoreError::Invalid(format!("cannot attach {}: {why}", abs.display()));
    let real = abs.canonicalize().map_err(|e| cannot(e.to_string()))?;
    let real = pled_harness_tools::strip_verbatim_prefix(real);
    let meta = std::fs::metadata(&real).map_err(|e| cannot(e.to_string()))?;
    let name = name.unwrap_or_else(|| {
        real.file_name()
            .and_then(|name| name.to_str())
            .map_or_else(|| real.display().to_string(), str::to_owned)
    });
    let (kind, size) = if meta.is_dir() {
        (FileKind::Dir, 0)
    } else if meta.is_file() {
        let kind = match FileKind::from_name(&name) {
            Some(kind) => kind,
            None => sniff(&real, &meta).map_err(|e| cannot(e.to_string()))?,
        };
        (kind, meta.len())
    } else {
        return Err(cannot("not a regular file or folder".to_owned()));
    };
    Ok(FileRef {
        path: real.to_string_lossy().into_owned(),
        name,
        size,
        kind,
    })
}

/// Whether looking at the content of `path` to tell text from binary is safe and useful: not
/// for an empty file (procfs and sysfs files report no size however much they hold) nor for
/// the kernel's pseudo-filesystems, where a read may block or never end.
fn worth_sniffing(path: &Path, meta: &std::fs::Metadata) -> bool {
    if meta.len() == 0 {
        return false;
    }
    !(cfg!(unix)
        && ["/proc", "/sys", "/dev"]
            .iter()
            .any(|root| path.starts_with(root)))
}

/// Text or binary: a NUL in the first [`SNIFF_BYTES`] makes it binary, as `read` judges it.
/// A file that is not looked at is text; `read` tells binary itself.
fn sniff(path: &Path, meta: &std::fs::Metadata) -> std::io::Result<FileKind> {
    if !worth_sniffing(path, meta) {
        return Ok(FileKind::Text);
    }
    let mut head = Vec::new();
    std::fs::File::open(path)?
        .take(SNIFF_BYTES)
        .read_to_end(&mut head)?;
    Ok(if head.contains(&0) {
        FileKind::Binary
    } else {
        FileKind::Text
    })
}

/// `files` as the newest entries of `known` (one that is there already moves up), the oldest
/// dropped past [`MAX_ATTACHED_PATHS`].
fn remember(known: &mut Vec<String>, files: impl IntoIterator<Item = String>) {
    for file in files {
        known.retain(|old| *old != file);
        known.push(file);
    }
    let excess = known.len().saturating_sub(MAX_ATTACHED_PATHS);
    drop(known.drain(..excess));
}

impl Session {
    /// Remembers the files among `files` as attached: for the rest of the session and after a
    /// resume, the main agent's read-only tools do not raise the secret-file prompt for exactly
    /// these. Called once the message that carries them is admitted, never before; a folder is
    /// not remembered (it grants nothing). The newest [`MAX_ATTACHED_PATHS`] are kept.
    pub(crate) fn allow_attached(&self, files: &[FileRef]) {
        let mut meta = self.meta.write().unwrap_or_else(|p| p.into_inner());
        remember(
            &mut meta.attached,
            files
                .iter()
                .filter(|file| file.kind != FileKind::Dir)
                .map(|file| file.path.clone()),
        );
    }

    /// Whether `path` is exactly a file the user attached (symlinks resolved). A path that
    /// cannot be resolved, or that names `..`, is not.
    pub fn path_attached(&self, path: &Path) -> bool {
        let meta = self.meta.read().unwrap_or_else(|p| p.into_inner());
        if meta.attached.is_empty() {
            return false;
        }
        if path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        {
            return false;
        }
        let Ok(real) = path.canonicalize() else {
            return false;
        };
        let real = pled_harness_tools::strip_verbatim_prefix(real);
        path_is_one_of(&real, &meta.attached, cfg!(windows))
    }
}
