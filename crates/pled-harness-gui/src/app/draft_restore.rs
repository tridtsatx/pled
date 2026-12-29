//! Bounded in-flight composer drafts and retry-batch draining into `AppUpdate::restored_drafts`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use pled_harness_i18n::t;
use pled_harness_types::{FileAttachment, ImageSource, Request, ToastLevel};

use crate::composer::{ComposerFile, ComposerImage};

use super::{AppModel, AppUpdate};

/// Full composer draft restored on upload failure, send failure, disconnect, or missing model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoredDraft {
    pub text: String,
    pub images: Vec<ComposerImage>,
    pub files: Vec<ComposerFile>,
}

/// Cap on in-flight composer drafts held solely to restore images/files if a send fails.
pub(crate) const MAX_IN_FLIGHT_DRAFTS: usize = 16;

impl AppModel {
    pub(crate) fn record_in_flight_draft(&mut self, msg_id: String, draft: RestoredDraft) {
        if let Some(pos) = self
            .in_flight_drafts
            .iter()
            .position(|(id, _)| id == &msg_id)
        {
            self.in_flight_drafts.remove(pos);
        }
        while self.in_flight_drafts.len() >= MAX_IN_FLIGHT_DRAFTS {
            self.in_flight_drafts.pop_front();
        }
        self.in_flight_drafts.push_back((msg_id, draft));
    }

    pub(crate) fn take_in_flight_draft(&mut self, msg_id: Option<&str>) -> Option<RestoredDraft> {
        let msg_id = msg_id?;
        let pos = self
            .in_flight_drafts
            .iter()
            .position(|(id, _)| id == msg_id)?;
        self.in_flight_drafts.remove(pos).map(|(_, draft)| draft)
    }

    pub(crate) fn drain_failed_retries(
        &mut self,
        push_toast: bool,
        now: Instant,
        update: &mut AppUpdate,
    ) {
        let batches = self.core.session.drain_retry_batches();
        if batches.is_empty() {
            return;
        }
        for batch in batches {
            for request in batch.requests {
                if let Request::UserMessage {
                    text,
                    images,
                    message_id,
                    files,
                    ..
                } = request
                {
                    let draft = self
                        .take_in_flight_draft(message_id.as_deref())
                        .unwrap_or_else(|| draft_from_request(text, images, files));
                    if !draft.text.is_empty() || !draft.images.is_empty() || !draft.files.is_empty()
                    {
                        update.restored_drafts.push(draft);
                    }
                }
            }
        }
        if push_toast {
            self.core.push_toast(
                ToastLevel::Warn,
                t!("app-prompt-not-sent-title"),
                Some(t!("app-prompt-not-sent-detail")),
                now,
            );
            update.toasts = true;
        }
        update.chrome = true;
    }
}

fn draft_from_request(
    text: String,
    images: Vec<ImageSource>,
    files: Vec<FileAttachment>,
) -> RestoredDraft {
    let mut restored_images = Vec::with_capacity(images.len());
    for image in images {
        match image {
            ImageSource::Bytes { mime, data } => {
                restored_images.push(ComposerImage {
                    bytes: Arc::from(data),
                    mime,
                    name: None,
                    path: None,
                    uploaded: None,
                });
            }
            ImageSource::Upload { hash, mime, name } => {
                restored_images.push(ComposerImage {
                    bytes: Arc::from([]),
                    mime,
                    name: (!name.trim().is_empty()).then_some(name),
                    path: None,
                    uploaded: Some(hash),
                });
            }
            ImageSource::Path(path) => {
                if let Ok(bytes) = std::fs::read(&path)
                    && let Some(mime) =
                        crate::composer::chips::detect_image_mime(&bytes, Some(&path))
                {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(ToOwned::to_owned);
                    restored_images.push(ComposerImage {
                        bytes: Arc::from(bytes),
                        mime: mime.to_owned(),
                        name,
                        path: Some(path),
                        uploaded: None,
                    });
                }
            }
            ImageSource::Stored { .. } => {}
        }
    }
    let mut restored_files = Vec::with_capacity(files.len());
    for file in files {
        match file {
            FileAttachment::Path { path } => {
                let path_buf = PathBuf::from(path);
                let meta = std::fs::metadata(&path_buf).ok();
                let is_dir = meta.as_ref().is_some_and(std::fs::Metadata::is_dir);
                let size_bytes = (!is_dir)
                    .then(|| meta.as_ref().map(std::fs::Metadata::len))
                    .flatten();
                let name = path_buf
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|n| !n.is_empty())
                    .map_or_else(|| path_buf.display().to_string(), ToOwned::to_owned);
                restored_files.push(ComposerFile {
                    path: Some(path_buf),
                    name,
                    size_bytes,
                    is_dir,
                    uploaded: None,
                    inline_bytes: None,
                });
            }
            FileAttachment::Upload { hash, name } => {
                restored_files.push(ComposerFile {
                    path: None,
                    name,
                    size_bytes: None,
                    is_dir: false,
                    uploaded: Some(hash),
                    inline_bytes: None,
                });
            }
        }
    }
    RestoredDraft {
        text,
        images: restored_images,
        files: restored_files,
    }
}
