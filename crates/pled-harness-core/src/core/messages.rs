//! Client message preparation, idempotent admission and subagent steering.

use std::collections::{BTreeMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use pled_harness_store::Store;
use pled_harness_types::{
    AgentId, Attachment, FileAttachment, FileRef, ImageSource, Reply, SessionId,
};

use super::Core;
use crate::path_read::Caller;
use crate::session::Session;

type UserMessageIdSet = HashSet<(String, u64)>;
pub(super) type SessionUserMessageIds = Arc<tokio::sync::Mutex<UserMessageIdSet>>;

pub(crate) fn user_message_fingerprint(text: &str, images: &[ImageSource]) -> u64 {
    fingerprint_with_files(text, images, &[])
}

/// [`user_message_fingerprint`] that also names the files the client attaches, as it asks for
/// them (a path, or the hash and name of an upload): a retry hashes the same whether or not
/// the files can still be resolved. A message without any keeps the value it always had, so a
/// stored admission still matches its retry.
pub(crate) fn fingerprint_with_files(
    text: &str,
    images: &[ImageSource],
    files: &[FileAttachment],
) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    images.len().hash(&mut hasher);
    for image in images {
        match image {
            ImageSource::Path(path) => {
                0u8.hash(&mut hasher);
                path.hash(&mut hasher);
            }
            ImageSource::Bytes { mime, data } => {
                1u8.hash(&mut hasher);
                mime.hash(&mut hasher);
                data.hash(&mut hasher);
            }
            // Content-addressed: the hash names the bytes.
            ImageSource::Stored { mime, hash, .. } => {
                2u8.hash(&mut hasher);
                mime.hash(&mut hasher);
                hash.hash(&mut hasher);
            }
            ImageSource::Upload { hash, mime, name } => {
                4u8.hash(&mut hasher);
                hash.hash(&mut hasher);
                mime.hash(&mut hasher);
                name.hash(&mut hasher);
            }
        }
    }
    if !files.is_empty() {
        3u8.hash(&mut hasher);
        files.len().hash(&mut hasher);
        for file in files {
            match file {
                FileAttachment::Path { path } => {
                    0u8.hash(&mut hasher);
                    path.hash(&mut hasher);
                }
                FileAttachment::Upload { hash, name } => {
                    1u8.hash(&mut hasher);
                    hash.hash(&mut hasher);
                    name.hash(&mut hasher);
                }
            }
        }
    }
    hasher.finish()
}

const ADMISSION_WARM_SESSIONS: u32 = 8;
const ADMISSION_WARM_PER_SESSION: usize = 1024;

pub(super) async fn warm_message_admissions(
    store: &Store,
) -> BTreeMap<SessionId, SessionUserMessageIds> {
    let filter = pled_harness_store::SessionFilter {
        cwd: None,
        limit: ADMISSION_WARM_SESSIONS,
    };
    let sessions = match store.list_sessions(filter).await {
        Ok(sessions) => sessions,
        Err(error) => {
            log::warn!("failed to list recent sessions for the message admission cache: {error}");
            return BTreeMap::new();
        }
    };
    let mut warmed: BTreeMap<SessionId, SessionUserMessageIds> = BTreeMap::new();
    for meta in sessions {
        match store.load_message_admissions_for_session(&meta.id).await {
            Ok(admissions) => {
                let ids: UserMessageIdSet = admissions
                    .into_iter()
                    .rev()
                    .take(ADMISSION_WARM_PER_SESSION)
                    .map(|admission| (admission.message_id, admission.fingerprint))
                    .collect();
                warmed.insert(meta.id, Arc::new(tokio::sync::Mutex::new(ids)));
            }
            Err(error) => {
                log::warn!(
                    "failed to warm the message admission cache for {}: {error}",
                    meta.id
                );
            }
        }
    }
    warmed
}

impl Core {
    /// One argument per field of `Request::UserMessage`, plus who sent it.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn handle_user_message(
        &self,
        session: Arc<Session>,
        text: String,
        images: Vec<ImageSource>,
        message_id: Option<String>,
        attachments: Vec<Attachment>,
        files: Vec<FileAttachment>,
        caller: Caller,
    ) -> Reply {
        if caller == Caller::Remote
            && images
                .iter()
                .any(|source| matches!(source, ImageSource::Path(_)))
        {
            return Reply::Error {
                message: "a remote client attaches images as bytes, not host paths".to_owned(),
            };
        }
        // Prompt images (paths, bytes) and base64 attachments are prepared
        // and stored first: the message keeps only `Stored` refs, so it
        // outlives the client's files, and a rejected image leaves the
        // session untouched.
        let prepared = async {
            let mut images = session
                .prepare_images(images, Some(self.uploads.clone()))
                .await?;
            images.extend(session.prepare_attachments(attachments).await?);
            Ok::<_, crate::CoreError>(images)
        }
        .await;
        let images = match prepared {
            Ok(images) => images,
            Err(e) => {
                return Reply::Error {
                    message: e.to_string(),
                };
            }
        };
        // The admission is decided on what the client sent, before its files are looked at:
        // a retry of a message the session already took answers from that admission, even
        // when an upload it names has been dropped from the store since.
        let admission = message_id.map(|message_id| {
            let fingerprint = fingerprint_with_files(&text, &images, &files);
            (message_id, fingerprint)
        });
        let admitted = match admission.as_ref() {
            Some((message_id, _)) => matches!(
                session
                    .store
                    .get_message_admission(&session.id, message_id)
                    .await,
                Ok(Some(_))
            ),
            None => false,
        };
        // Attached files are only looked at: the message keeps a reference to each. The
        // session starts allowing them when the message is admitted, not here.
        let attached = if admitted {
            Ok(Vec::new())
        } else {
            crate::attached::resolve(files, session.meta().cwd, self.uploads.clone(), caller).await
        };
        match attached {
            Ok(attached) => {
                self.submit_client_user_message(&session, text, images, attached, admission, caller)
                    .await
            }
            Err(e) => Reply::Error {
                message: e.to_string(),
            },
        }
    }

    async fn submit_client_user_message(
        &self,
        session: &Arc<Session>,
        text: String,
        images: Vec<ImageSource>,
        files: Vec<FileRef>,
        admission: Option<(String, u64)>,
        caller: Caller,
    ) -> Reply {
        let result = session
            .submit_user_message_inner(text, images, files, admission.clone(), caller)
            .await;

        if let Some((message_id, fingerprint)) = admission
            && result.is_ok()
        {
            let ids = self
                .user_message_ids
                .write()
                .await
                .entry(session.id.clone())
                .or_default()
                .clone();
            ids.lock().await.insert((message_id, fingerprint));
        }

        match result {
            Ok(_) => Reply::Ok,
            Err(error) => Reply::Error {
                message: error.to_string(),
            },
        }
    }
}

pub(super) async fn steer_agent(
    session: Arc<Session>,
    target: AgentId,
    text: String,
    resume_stopped: bool,
) -> Reply {
    // UI human may steer any live descendant in this session. The
    // human is the user, so `Consent::Own` covers a stop the user
    // made — `resume_stopped = false` is the explicit gate that
    // keeps a stopped child stopped without that consent.
    if target.is_main() {
        return Reply::Error {
            message: "use UserMessage to steer the main agent".to_string(),
        };
    }
    // Production dispatch enforces the wire contract itself:
    // `Request::validate` is advisory (daemon never calls it), so a
    // blank steer must be rejected here, not delivered as an empty
    // orchestrator injection. Oversized text is refused at the real
    // 8K message cap (`AGENT_MESSAGE_CAP_CHARS`) before `rpc::send`
    // — never silently truncated there.
    if text.trim().is_empty() {
        return Reply::Error {
            message: "steer text must not be blank".to_string(),
        };
    }
    if text.chars().count() > pled_harness_types::AGENT_MESSAGE_CAP_CHARS {
        return Reply::Error {
            message: format!(
                "steer text is {} chars over the limit of {} chars",
                text.chars().count(),
                pled_harness_types::AGENT_MESSAGE_CAP_CHARS
            ),
        };
    }
    let Some(child) = session.agent(&target) else {
        return Reply::Error {
            message: format!("agent not found: {target}"),
        };
    };
    let parent_id = match child.info().parent {
        Some(id) if session.agent(&id).is_some() => id,
        _ => {
            return Reply::Error {
                message: format!("agent {target} has no live parent in this session"),
            };
        }
    };
    let Some(parent) = session.agent(&parent_id) else {
        return Reply::Error {
            message: format!("agent not found: {parent_id}"),
        };
    };
    if !resume_stopped && child.mailbox.held_by_user(crate::rpc::Consent::Own) {
        return Reply::Error {
            message: crate::rpc::kept_stopped(&target, crate::rpc::Consent::Absent),
        };
    }
    let consent = if resume_stopped {
        crate::rpc::Consent::Own
    } else {
        crate::rpc::Consent::Absent
    };
    match crate::rpc::send(&session, &parent, &target, &text, consent).await {
        Ok(_) => Reply::Ok,
        Err(e) => Reply::Error {
            message: e.to_string(),
        },
    }
}
