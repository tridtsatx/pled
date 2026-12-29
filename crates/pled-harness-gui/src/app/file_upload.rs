//! A message for a remote host whose files are still on this computer: they are uploaded
//! first, one after another, and the message goes out when the host holds all of them.
//!
//! Nothing is queued or retried here: the files and the message ride one background job, and
//! when it ends the result is folded back (`fold_uploads_done`): the message is sent, or the
//! user is told which file did not make it and gets the text back in the draft.

use std::time::Instant;

use pled_harness_app::action::Action;
use pled_harness_app::state::SessionContext;
use pled_harness_client::ClientError;
use pled_harness_i18n::t;
use pled_harness_types::{FileAttachment, ImageSource, Request, ToastLevel};

use super::file_plan::{FileSlot, ImageSlot};
use super::hooks::{GuiBg, GuiBgResponse};
use super::{AppModel, AppUpdate, RestoredDraft};

pub(super) struct UploadsDone {
    pub(super) context: SessionContext,
    pub(super) request: Request,
    pub(super) host: String,
    pub(super) send_now: bool,
    pub(super) result: Result<(Vec<ImageSource>, Vec<FileAttachment>), UploadFailure>,
}

/// What went wrong with an upload: the file and the reason.
#[derive(Debug)]
pub struct UploadFailure {
    pub name: String,
    pub error: ClientError,
}

impl AppModel {
    /// Uploads the `Upload` / `UploadBytes` image and file slots (the rest go as they are)
    /// and then sends `request` with all of them attached. A progress toast is shown for
    /// remote hosts.
    pub(super) fn send_after_uploads(
        &mut self,
        request: Request,
        image_slots: Vec<ImageSlot>,
        file_slots: Vec<FileSlot>,
        send_now: bool,
        update: &mut AppUpdate,
    ) {
        let Some(client) = self.client.clone() else {
            let msg_id = match &request {
                Request::UserMessage { message_id, .. } => message_id.as_deref(),
                _ => None,
            };
            if let Some(draft) = self.take_in_flight_draft(msg_id) {
                update.restored_drafts.push(draft);
            } else if let Request::UserMessage { text, .. } = request {
                update.restored_drafts.push(RestoredDraft {
                    text,
                    images: Vec::new(),
                    files: Vec::new(),
                });
            }
            self.core.push_toast(
                ToastLevel::Error,
                t!("shell-auth-error-not-connected"),
                None,
                Instant::now(),
            );
            update.toasts = true;
            update.chrome = true;
            return;
        };
        let host = self
            .remote
            .as_ref()
            .map_or("", |host| host.name())
            .to_owned();
        if self.remote.is_some() {
            let count = image_slots
                .iter()
                .filter(|slot| matches!(slot, ImageSlot::UploadBytes { .. }))
                .count()
                + file_slots
                    .iter()
                    .filter(|slot| {
                        matches!(slot, FileSlot::Upload(_) | FileSlot::UploadBytes { .. })
                    })
                    .count();
            self.core.push_toast(
                ToastLevel::Info,
                t!("shell-upload-title", count = count, host = &host),
                Some(t!("shell-upload-body")),
                Instant::now(),
            );
            update.toasts = true;
        }

        let context = self.core.session_context();
        let tx = self.bg_tx.clone();
        self.rt_handle.spawn(async move {
            let mut images = Vec::with_capacity(image_slots.len());
            let mut files = Vec::with_capacity(file_slots.len());
            let mut failure = None;
            for slot in image_slots {
                match slot {
                    ImageSlot::Ready(source) => images.push(source),
                    ImageSlot::UploadBytes { name, mime, bytes } => {
                        match client.upload_bytes(&name, &bytes).await {
                            Ok(uploaded) => images.push(ImageSource::Upload {
                                hash: uploaded.hash,
                                mime,
                                name: uploaded.name,
                            }),
                            Err(error) => {
                                failure = Some(UploadFailure { name, error });
                                break;
                            }
                        }
                    }
                }
            }
            if failure.is_none() {
                for slot in file_slots {
                    match slot {
                        FileSlot::Ready(file) => files.push(file),
                        FileSlot::Upload(path) => match client.upload_file(&path).await {
                            Ok(uploaded) => files.push(FileAttachment::Upload {
                                hash: uploaded.hash,
                                name: uploaded.name,
                            }),
                            Err(error) => {
                                let name = path.file_name().map_or_else(
                                    || path.display().to_string(),
                                    |n| n.to_string_lossy().into_owned(),
                                );
                                failure = Some(UploadFailure { name, error });
                                break;
                            }
                        },
                        FileSlot::UploadBytes { name, bytes } => {
                            match client.upload_bytes(&name, &bytes).await {
                                Ok(uploaded) => files.push(FileAttachment::Upload {
                                    hash: uploaded.hash,
                                    name: uploaded.name,
                                }),
                                Err(error) => {
                                    failure = Some(UploadFailure { name, error });
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            let result = match failure {
                Some(failure) => Err(failure),
                None => Ok((images, files)),
            };
            let _ = tx.send(GuiBg::Frontend(GuiBgResponse::UploadsDone {
                context,
                request: Box::new(request),
                host,
                send_now,
                result,
            }));
        });
    }

    /// The uploads of a message ended: send it with its images and files, or say which one
    /// failed and put the full draft back into the composer. A session left in the meantime
    /// drops the message with it.
    pub(super) fn fold_uploads_done(
        &mut self,
        done: UploadsDone,
        now: Instant,
        update: &mut AppUpdate,
    ) {
        let UploadsDone {
            context,
            request,
            host,
            send_now,
            result,
        } = done;
        let msg_id = match &request {
            Request::UserMessage { message_id, .. } => message_id.clone(),
            _ => None,
        };
        if self.core.session_context() != context {
            let _ = self.take_in_flight_draft(msg_id.as_deref());
            return;
        }
        match result {
            Ok((uploaded_images, attached)) => {
                let Request::UserMessage {
                    text,
                    message_id,
                    attachments,
                    ..
                } = request
                else {
                    return;
                };
                let request = Request::UserMessage {
                    text,
                    images: uploaded_images,
                    message_id,
                    attachments,
                    files: attached,
                };
                let action = if send_now {
                    Action::SendNow(request)
                } else {
                    Action::Send(request)
                };
                self.dispatch_ui_action_into(action, update);
                update.transcript = true;
                update.chrome = true;
            }
            Err(failure) => {
                let title = if host.is_empty() {
                    t!("shell-upload-local-failed-title", name = &failure.name)
                } else {
                    t!(
                        "shell-upload-failed-title",
                        name = &failure.name,
                        host = &host
                    )
                };
                self.core.push_toast(
                    ToastLevel::Error,
                    title,
                    Some(t!(
                        "shell-upload-failed-body",
                        error = failure.error.to_string()
                    )),
                    now,
                );
                update.toasts = true;
                update.chrome = true;
                if let Some(draft) = self.take_in_flight_draft(msg_id.as_deref()) {
                    update.restored_drafts.push(draft);
                } else if let Request::UserMessage { text, .. } = request
                    && !text.trim().is_empty()
                {
                    update.restored_drafts.push(RestoredDraft {
                        text,
                        images: Vec::new(),
                        files: Vec::new(),
                    });
                }
            }
        }
    }
}
