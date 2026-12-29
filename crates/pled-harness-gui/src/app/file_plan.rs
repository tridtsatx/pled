//! Which of a message's files go as they are and which a remote host has to be sent first.

use std::path::PathBuf;
use std::sync::Arc;

use pled_harness_i18n::t;
use pled_harness_types::protocol::PROMPT_MAX_IMAGES;
use pled_harness_types::{FileAttachment, ImageSource};

use crate::composer::{ComposerFile, ComposerImage};

use super::commands::{MAX_IMAGE_INPUT_BYTES, MAX_TOTAL_IMAGE_BYTES};

#[cfg(test)]
#[path = "file_plan_tests.rs"]
mod file_plan_tests;

/// One image of a message, in the order the user attached them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageSlot {
    /// Goes into `Request::UserMessage.images` as-is (`Path` for local disk files,
    /// `Upload` for already-uploaded recalled images).
    Ready(ImageSource),
    /// In-memory image bytes (clipboard pastes and all remote-window images),
    /// uploaded via `Request::UploadChunk` / `Client::upload_bytes` in 384 KiB chunks.
    UploadBytes {
        name: String,
        mime: String,
        bytes: Arc<[u8]>,
    },
}

/// Plans [`ComposerImage`] payloads into [`ImageSlot`] entries while enforcing protocol
/// count ([`PROMPT_MAX_IMAGES`]), per-image ([`MAX_IMAGE_INPUT_BYTES`]), and total
/// ([`MAX_TOTAL_IMAGE_BYTES`]) size caps.
///
/// Local disk images stay `ImageSlot::Ready(ImageSource::Path(_))` (zero wire bytes);
/// clipboard pastes and all remote-window images use `ImageSlot::UploadBytes` so they
/// travel via `Request::UploadChunk` instead of inflating a single NDJSON line.
pub fn plan_images(images: Vec<ComposerImage>, remote: bool) -> (Vec<ImageSlot>, Vec<String>) {
    let mut out = Vec::with_capacity(images.len().min(PROMPT_MAX_IMAGES));
    let mut warnings = Vec::new();
    let mut total_bytes: usize = 0;

    for (idx, img) in images.into_iter().enumerate() {
        if out.len() >= PROMPT_MAX_IMAGES {
            warnings.push(t!("shell-image-warn-too-many", max = PROMPT_MAX_IMAGES));
            break;
        }
        let mime = if img.mime.trim().is_empty() {
            "image/png".to_owned()
        } else {
            img.mime
        };
        let label = img
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .or_else(|| img.path.as_ref().map(|p| p.display().to_string()))
            .unwrap_or_else(|| t!("shell-image-default-label", index = idx + 1));

        let byte_len = if !img.bytes.is_empty() {
            img.bytes.len()
        } else if let Some(path) = &img.path {
            std::fs::metadata(path)
                .map(|m| usize::try_from(m.len()).unwrap_or(usize::MAX))
                .unwrap_or(0)
        } else {
            0
        };

        if byte_len > MAX_IMAGE_INPUT_BYTES {
            warnings.push(t!(
                "shell-image-warn-too-large",
                label = &label,
                mib = MAX_IMAGE_INPUT_BYTES / (1024 * 1024)
            ));
            continue;
        }
        if total_bytes.saturating_add(byte_len) > MAX_TOTAL_IMAGE_BYTES {
            warnings.push(t!(
                "shell-image-warn-total-too-large",
                label = &label,
                mib = MAX_TOTAL_IMAGE_BYTES / (1024 * 1024)
            ));
            continue;
        }

        if let Some(hash) = img.uploaded {
            let name = img
                .name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| format!("image-{}.{}", idx + 1, mime_extension(&mime)));
            total_bytes = total_bytes.saturating_add(byte_len);
            out.push(ImageSlot::Ready(ImageSource::Upload { hash, mime, name }));
        } else if !remote && let Some(path) = img.path {
            total_bytes = total_bytes.saturating_add(byte_len);
            out.push(ImageSlot::Ready(ImageSource::Path(path)));
        } else if !img.bytes.is_empty() {
            let name = img
                .name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| format!("image-{}.{}", idx + 1, mime_extension(&mime)));
            total_bytes = total_bytes.saturating_add(byte_len);
            out.push(ImageSlot::UploadBytes {
                name,
                mime,
                bytes: img.bytes,
            });
        } else {
            warnings.push(t!("shell-image-warn-empty", label = &label));
        }
    }

    (out, warnings)
}

/// The image sources when no slot needs an upload.
pub fn ready_images(slots: &[ImageSlot]) -> Option<Vec<ImageSource>> {
    slots
        .iter()
        .map(|slot| match slot {
            ImageSlot::Ready(source) => Some(source.clone()),
            ImageSlot::UploadBytes { .. } => None,
        })
        .collect()
}

fn mime_extension(mime: &str) -> &'static str {
    match mime.trim().to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        "image/tiff" => "tiff",
        _ => "png",
    }
}

/// One file of a message, in the order the user attached them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileSlot {
    /// Goes into the message as it is.
    Ready(FileAttachment),
    /// A file on this computer the remote host does not hold yet.
    Upload(PathBuf),
    /// In-memory UTF-8 bytes (e.g. an auto-wrapped large paste) uploaded via
    /// `Request::UploadChunk` / `Client::upload_bytes` for both local and remote daemons.
    UploadBytes { name: String, bytes: Arc<[u8]> },
}

/// `files` as slots. Inline paste bytes always go through [`FileSlot::UploadBytes`] so local
/// and remote daemons receive them identically. Otherwise the daemon of this computer reads a
/// path itself; a remote host cannot, so a file is `Upload` there unless it was already sent
/// (a queued message taken back into the draft), and a chip with neither a path, inline bytes,
/// nor an upload has nothing to attach.
pub fn plan_files(files: Vec<ComposerFile>, remote: bool) -> Vec<FileSlot> {
    files
        .into_iter()
        .filter_map(|file| {
            if let Some(bytes) = file.inline_bytes {
                return Some(FileSlot::UploadBytes {
                    name: file.name,
                    bytes,
                });
            }
            match (file.uploaded, file.path) {
                (Some(hash), _) => Some(FileSlot::Ready(FileAttachment::Upload {
                    hash,
                    name: file.name,
                })),
                (None, Some(path)) if remote => Some(FileSlot::Upload(path)),
                (None, Some(path)) => Some(FileSlot::Ready(FileAttachment::Path {
                    path: path.to_string_lossy().into_owned(),
                })),
                (None, None) => None,
            }
        })
        .collect()
}

/// The attachments when no slot needs an upload.
pub fn ready_files(slots: &[FileSlot]) -> Option<Vec<FileAttachment>> {
    slots
        .iter()
        .map(|slot| match slot {
            FileSlot::Ready(file) => Some(file.clone()),
            FileSlot::Upload(_) | FileSlot::UploadBytes { .. } => None,
        })
        .collect()
}
