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
use pled_harness_types::{FileAttachment, Request, ToastLevel};

use super::file_plan::FileSlot;
use super::hooks::{GuiBg, GuiBgResponse};
use super::{AppModel, AppUpdate};

pub(super) struct UploadsDone {
    pub(super) context: SessionContext,
    pub(super) request: Request,
    pub(super) host: String,
    pub(super) send_now: bool,
    pub(super) result: Result<Vec<FileAttachment>, UploadFailure>,
}

/// What went wrong with an upload: the file and the reason.
#[derive(Debug)]
pub struct UploadFailure {
    pub name: String,
    pub error: ClientError,
}

impl AppModel {
    /// Uploads the `Upload` slots (the rest go as they are) and then sends `request` with
    /// all of them attached. A toast says what is going on while it takes time.
    pub(super) fn send_after_uploads(
        &mut self,
        request: Request,
        slots: Vec<FileSlot>,
        send_now: bool,
        update: &mut AppUpdate,
    ) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let host = self
            .remote
            .as_ref()
            .map_or("", |host| host.name())
            .to_owned();
        let count = slots
            .iter()
            .filter(|slot| matches!(slot, FileSlot::Upload(_)))
            .count();
        self.core.push_toast(
            ToastLevel::Info,
            t!("shell-upload-title", count = count, host = &host),
            Some(t!("shell-upload-body")),
            Instant::now(),
        );
        update.toasts = true;

        let context = self.core.session_context();
        let tx = self.bg_tx.clone();
        self.rt_handle.spawn(async move {
            let mut files = Vec::with_capacity(slots.len());
            let mut failure = None;
            for slot in slots {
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
                }
            }
            let result = match failure {
                Some(failure) => Err(failure),
                None => Ok(files),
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

    /// The uploads of a message ended: send it with its files, or say which one failed and put
    /// its text back in the draft. A session left in the meantime drops the message with it.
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
        if self.core.session_context() != context {
            return;
        }
        match result {
            Ok(attached) => {
                let Request::UserMessage {
                    text,
                    images,
                    message_id,
                    attachments,
                    ..
                } = request
                else {
                    return;
                };
                let request = Request::UserMessage {
                    text,
                    images,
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
                self.core.push_toast(
                    ToastLevel::Error,
                    t!(
                        "shell-upload-failed-title",
                        name = &failure.name,
                        host = &host
                    ),
                    Some(t!(
                        "shell-upload-failed-body",
                        error = failure.error.to_string()
                    )),
                    now,
                );
                update.toasts = true;
                if let Request::UserMessage { text, .. } = request
                    && !text.trim().is_empty()
                {
                    update.prompt_insertions.push(text);
                }
            }
        }
    }
}
