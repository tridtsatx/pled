//! Background event forwarding, identity loading, and chunked uploads for `RcEngine`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use pled_harness_client::{Client, ClientEvent, EventReceiver};
use pled_harness_remote::device::DeviceIdentity;
use pled_harness_remote_client::hosts::RemoteHost;
use pled_harness_remote_client::identity_path;
use pled_harness_types::{Event, MAX_UPLOAD_BYTES, Reply, Request, UPLOAD_CHUNK_BYTES};
use sha2::{Digest, Sha256};

use crate::convert::{
    connection_state_from_event, map_client_err, session_status_str, snapshot_status_str,
    to_auth_info, to_model_info, to_permission_request, to_question_request, to_session_meta,
    to_task_info, to_transcript_item,
};
use crate::hosts::VaultAdapter;
use crate::types::{RcConnectionState, RcError, RcEventListener, RcUploadedFile};

pub fn load_host_identity(
    target: &RemoteHost,
    vault: &VaultAdapter,
) -> Result<DeviceIdentity, RcError> {
    let path = identity_path(target.dir());
    DeviceIdentity::load_protected(&path, vault)
        .map_err(|err| RcError::Vault {
            reason: err.to_string(),
        })?
        .ok_or_else(|| RcError::NotPaired {
            host: target.name().to_owned(),
        })
}

pub fn unexpected(request: &str, reply: Reply) -> RcError {
    RcError::Protocol {
        reason: format!("unexpected reply to {request}: {reply:?}"),
    }
}

pub async fn upload_bytes(
    client: &Client,
    name: String,
    bytes: Vec<u8>,
) -> Result<RcUploadedFile, RcError> {
    let size = u64::try_from(bytes.len()).map_err(|_| RcError::InvalidArgument {
        reason: "upload size overflow".to_owned(),
    })?;
    if size > MAX_UPLOAD_BYTES {
        return Err(RcError::InvalidArgument {
            reason: format!("{name} is {size} bytes, over the {MAX_UPLOAD_BYTES} byte limit"),
        });
    }
    let hash: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let mut offset = 0usize;
    let mut upload_id: Option<String> = None;
    loop {
        let end = offset.saturating_add(UPLOAD_CHUNK_BYTES).min(bytes.len());
        let slice = &bytes[offset..end];
        let req = Request::UploadChunk {
            sha256: hash.clone(),
            name: name.clone(),
            size,
            offset: offset as u64,
            upload: upload_id.clone(),
            data: base64::engine::general_purpose::STANDARD.encode(slice),
        };
        match client.request(req).await.map_err(map_client_err)? {
            Reply::Upload(progress) if progress.done => {
                return Ok(RcUploadedFile { hash, name, size });
            }
            Reply::Upload(progress) => {
                if slice.is_empty() || progress.received != end as u64 {
                    return Err(RcError::Protocol {
                        reason: format!(
                            "upload offset mismatch: server holds {}, expected {end}",
                            progress.received
                        ),
                    });
                }
                offset = end;
                upload_id = progress.upload;
            }
            Reply::Error { message } => return Err(RcError::Daemon { reason: message }),
            other => return Err(unexpected("upload_file", other)),
        }
    }
}

pub async fn forward_events(
    host_name: String,
    host_dir: std::path::PathBuf,
    host_name_handle: Arc<std::sync::RwLock<Option<String>>>,
    mut rx: EventReceiver,
    listener: Arc<dyn RcEventListener>,
    connection: Arc<Mutex<RcConnectionState>>,
    session_statuses: Arc<Mutex<HashMap<String, String>>>,
) {
    while let Some(client_event) = rx.recv().await {
        let machine_name = if matches!(&client_event, ClientEvent::Connected { .. }) {
            let live = host_name_handle
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
                .and_then(|raw| crate::hosts::sanitize_machine_name(&raw));
            if let Some(name) = &live {
                crate::hosts::save_machine_name(&host_dir, name);
                Some(name.clone())
            } else {
                crate::hosts::load_machine_name(&host_dir)
            }
        } else {
            None
        };
        if let Some(state) = connection_state_from_event(&host_name, machine_name, &client_event) {
            *connection
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = state.clone();
            listener.on_connection_state(state);
        }
        match client_event {
            ClientEvent::Snapshot { snapshot, .. } => {
                let status = snapshot_status_str(&snapshot);
                let session_id = snapshot.meta.id.as_str().to_owned();
                session_statuses
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .insert(session_id.clone(), status.clone());
                listener.on_sessions_changed(vec![to_session_meta(&snapshot.meta, Some(&status))]);
                listener.on_session_status(session_id, status);
                listener.on_transcript_update(
                    snapshot.transcript.iter().map(to_transcript_item).collect(),
                );
                for perm in &snapshot.pending_permissions {
                    listener.on_permission_request(to_permission_request(perm));
                }
                for question in &snapshot.pending_questions {
                    listener.on_question_request(to_question_request(question));
                }
                for task in &snapshot.tasks {
                    listener.on_task_update(to_task_info(task));
                }
            }
            ClientEvent::AttachFailed { reason, .. } => {
                listener.on_error(reason);
            }
            ClientEvent::Event { event, .. } => {
                forward_daemon_event(event, &listener, &connection, &session_statuses)
            }
            ClientEvent::Connected { .. }
            | ClientEvent::Disconnected { .. }
            | ClientEvent::Reconnecting { .. }
            | ClientEvent::ResyncNeeded { .. } => {}
        }
    }
}

fn forward_daemon_event(
    event: Event,
    listener: &Arc<dyn RcEventListener>,
    connection: &Arc<Mutex<RcConnectionState>>,
    session_statuses: &Arc<Mutex<HashMap<String, String>>>,
) {
    match event {
        Event::SessionUpdated(meta) => {
            let status = session_statuses
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(meta.id.as_str())
                .cloned();
            listener.on_sessions_changed(vec![to_session_meta(&meta, status.as_deref())]);
        }
        Event::SessionStatus { session, status } => {
            let status_str = session_status_str(status);
            let session_id = session.as_str().to_owned();
            session_statuses
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(session_id.clone(), status_str.clone());
            listener.on_session_status(session_id, status_str);
        }
        Event::ItemAdded(item) | Event::ItemUpdated(item) => {
            listener.on_transcript_update(vec![to_transcript_item(&item)]);
        }
        Event::PermissionRequested(req) => {
            listener.on_permission_request(to_permission_request(&req));
        }
        Event::QuestionAsked(question) => {
            listener.on_question_request(to_question_request(&question));
        }
        Event::TaskAdded(task) | Event::TaskUpdated(task) => {
            listener.on_task_update(to_task_info(&task));
        }
        Event::ModelsUpdated { models } => {
            listener.on_models_updated(models.iter().map(to_model_info).collect());
        }
        Event::AuthUpdated(auth) => {
            listener.on_auth_updated(to_auth_info(&auth));
        }
        Event::Toast { title, detail, .. } => {
            let message = match detail {
                Some(detail) if !detail.is_empty() => format!("{title}: {detail}"),
                _ => title,
            };
            listener.on_error(message);
        }
        Event::VoiceError { message, .. } => listener.on_error(message),
        Event::DaemonShuttingDown => {
            let state = RcConnectionState::Disconnected {
                reason: Some("daemon shutting down".to_owned()),
            };
            *connection
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = state.clone();
            listener.on_connection_state(state);
        }
        _ => {}
    }
}
