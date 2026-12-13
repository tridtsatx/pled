//! Client message preparation, idempotent admission and subagent steering.

use std::collections::{BTreeMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use pled_harness_store::Store;
use pled_harness_types::{AgentId, Attachment, ImageSource, Reply, SessionId};

use super::Core;
use crate::session::Session;

type UserMessageIdSet = HashSet<(String, u64)>;
pub(super) type SessionUserMessageIds = Arc<tokio::sync::Mutex<UserMessageIdSet>>;

pub(crate) fn user_message_fingerprint(text: &str, images: &[ImageSource]) -> u64 {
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
    pub(super) async fn handle_user_message(
        &self,
        session: Arc<Session>,
        text: String,
        images: Vec<ImageSource>,
        message_id: Option<String>,
        attachments: Vec<Attachment>,
    ) -> Reply {
        // Prompt images (paths, bytes) and base64 attachments are prepared
        // and stored first: the message keeps only `Stored` refs, so it
        // outlives the client's files, and a rejected image leaves the
        // session untouched.
        let prepared = async {
            let mut images = session.prepare_images(images).await?;
            images.extend(session.prepare_attachments(attachments).await?);
            Ok::<_, crate::CoreError>(images)
        }
        .await;
        match prepared {
            Ok(images) => {
                self.submit_client_user_message(&session, text, images, message_id)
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
        message_id: Option<String>,
    ) -> Reply {
        let admission =
            message_id.map(|message_id| (message_id, user_message_fingerprint(&text, &images)));
        let result = match admission.as_ref() {
            None => session.submit_user_message_with_images(text, images).await,
            Some((message_id, fingerprint)) => {
                session
                    .submit_user_message_with_images_idempotent(
                        text,
                        images,
                        message_id.clone(),
                        *fingerprint,
                    )
                    .await
            }
        };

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
