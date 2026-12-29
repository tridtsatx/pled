//! Session admission, idempotency records and attach leases.

use std::sync::Arc;

use pled_harness_core::core::SessionLease;
use pled_harness_core::path_read::Caller;
use pled_harness_core::{Core, CoreError};
use pled_harness_store::Store;
use pled_harness_store::queries::{AttachAdmission, AttachAdmissionResult, SessionFilter};
use pled_harness_types::ids::ClientId;
use pled_harness_types::{Attach, SessionId};

use super::ServerControl;
use crate::remote::ConnectionOrigin;

const ATTACH_LEASE_ATTEMPTS: usize = 3;

fn idempotent_session_id(client_id: &ClientId, idempotency_key: &str) -> SessionId {
    let client_bytes = client_id.as_str().as_bytes();
    let key_bytes = idempotency_key.as_bytes();
    let digest = pled_harness_remote::keys::blake2s_chunks(&[
        &(client_bytes.len() as u64).to_be_bytes(),
        client_bytes,
        &(key_bytes.len() as u64).to_be_bytes(),
        key_bytes,
    ]);
    SessionId::new(format!(
        "pled-attach-{}",
        pled_harness_remote::keys::hex(&digest)
    ))
}

fn attach_fingerprint(attach: &Attach) -> Result<String, String> {
    serde_json::to_string(attach).map_err(|error| error.to_string())
}

/// Why an attach opened no session. `NoModel` goes out as its own reply
/// (`Reply::NoModel`) so a client can onboard instead of failing.
#[derive(Debug)]
pub(super) enum AttachRefusal {
    NoModel,
    Other(String),
}

impl From<CoreError> for AttachRefusal {
    fn from(error: CoreError) -> Self {
        match error {
            CoreError::NoModel => Self::NoModel,
            other => Self::Other(other.to_string()),
        }
    }
}

impl From<String> for AttachRefusal {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

impl std::fmt::Display for AttachRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoModel => write!(f, "{}", CoreError::NoModel),
            Self::Other(message) => f.write_str(message),
        }
    }
}

async fn open_recorded_attach(
    core: &Core,
    record: &AttachAdmission,
    attach: &Attach,
    idempotency_key: &str,
    caller: Caller,
) -> Result<SessionId, AttachRefusal> {
    match core
        .open_session(Attach::Resume {
            session: record.session_id.clone(),
        })
        .await
    {
        Ok(session) if session == record.session_id => Ok(session),
        Ok(session) => Err(AttachRefusal::Other(format!(
            "idempotency key {idempotency_key:?} resolved session {session} instead of recorded {}",
            record.session_id
        ))),
        Err(CoreError::SessionNotFound(_)) if record.allow_create => {
            let new_attach = match attach {
                Attach::New {
                    cwd,
                    model,
                    effort,
                    mode,
                    profile,
                    max_turns,
                    max_budget_usd,
                } => Attach::New {
                    cwd: cwd.clone(),
                    model: model.clone(),
                    effort: *effort,
                    mode: *mode,
                    profile: *profile,
                    max_turns: *max_turns,
                    max_budget_usd: *max_budget_usd,
                },
                Attach::Latest { cwd } => Attach::New {
                    cwd: cwd.clone(),
                    model: None,
                    effort: None,
                    mode: None,
                    profile: None,
                    max_turns: None,
                    max_budget_usd: None,
                },
                Attach::Resume { .. } => {
                    return Err(AttachRefusal::Other(
                        "resume attach cannot recreate a missing session".to_string(),
                    ));
                }
            };
            let session = core
                .open_session_with_id_from(new_attach, record.session_id.clone(), caller)
                .await?;
            if session == record.session_id {
                return Ok(session);
            }
            Err(AttachRefusal::Other(format!(
                "idempotency key {idempotency_key:?} resolved session {session} instead of recorded {}",
                record.session_id
            )))
        }
        Err(CoreError::SessionNotFound(_)) => Err(AttachRefusal::Other(format!(
            "idempotency key {idempotency_key:?} points to missing session {}",
            record.session_id
        ))),
        Err(error) => Err(error.into()),
    }
}

async fn open_idempotent_attach(
    core: &Core,
    store: &Store,
    client_id: &ClientId,
    idempotency_key: &str,
    attach: Attach,
    caller: Caller,
) -> Result<SessionId, AttachRefusal> {
    let fingerprint = attach_fingerprint(&attach)?;
    if let Some(record) = store
        .get_attach_admission(client_id, idempotency_key)
        .await
        .map_err(|error| format!("attach admission lookup failed: {error}"))?
    {
        if record.fingerprint != fingerprint {
            return Err(AttachRefusal::Other(format!(
                "idempotency key {idempotency_key:?} was already used with a different attach payload"
            )));
        }
        if record.allow_create
            && record.session_id != idempotent_session_id(client_id, idempotency_key)
        {
            return Err(AttachRefusal::Other(format!(
                "idempotency key {idempotency_key:?} has an invalid recovery target {}",
                record.session_id
            )));
        }
        return open_recorded_attach(core, &record, &attach, idempotency_key, caller).await;
    }

    let (session_id, allow_create) = match &attach {
        Attach::New { .. } => (idempotent_session_id(client_id, idempotency_key), true),
        Attach::Latest { cwd } => {
            let selected = store
                .list_sessions(SessionFilter {
                    cwd: Some(cwd.clone()),
                    limit: 1,
                })
                .await
                .map_err(|error| format!("latest session lookup failed: {error}"))?
                .into_iter()
                .next()
                .map(|session| session.id)
                .or_else(|| {
                    core.session_ids()
                        .into_iter()
                        .filter_map(|id| core.session(&id))
                        .filter(|session| session.meta().cwd == cwd.as_path())
                        .max_by_key(|session| session.meta().updated_at_ms)
                        .map(|session| session.id.clone())
                });
            selected.map_or(
                (idempotent_session_id(client_id, idempotency_key), true),
                |session| (session, false),
            )
        }
        Attach::Resume { .. } => {
            return Err(AttachRefusal::Other(
                "idempotency keys are only supported for new and latest attach".to_string(),
            ));
        }
    };

    let record = match store
        .admit_attach(
            client_id,
            idempotency_key,
            &fingerprint,
            &session_id,
            allow_create,
        )
        .await
        .map_err(|error| format!("attach admission failed: {error}"))?
    {
        AttachAdmissionResult::Admitted(record) | AttachAdmissionResult::Duplicate(record) => {
            record
        }
        AttachAdmissionResult::Conflict(_) => {
            return Err(AttachRefusal::Other(format!(
                "idempotency key {idempotency_key:?} was already used with a different attach payload"
            )));
        }
    };
    if record.fingerprint != fingerprint {
        return Err(AttachRefusal::Other(format!(
            "idempotency key {idempotency_key:?} was already used with a different attach payload"
        )));
    }
    if record.allow_create && record.session_id != idempotent_session_id(client_id, idempotency_key)
    {
        return Err(AttachRefusal::Other(format!(
            "idempotency key {idempotency_key:?} has an invalid recovery target {}",
            record.session_id
        )));
    }
    open_recorded_attach(core, &record, &attach, idempotency_key, caller).await
}

pub(super) type Attachment = (
    SessionLease,
    Option<pled_harness_core::permissions::HeadlessAttachment>,
);

pub(super) fn release_attach_lease(core: &Core, lease: &mut Option<Attachment>) {
    if let Some((lease, _headless)) = lease.take() {
        core.release_lease(&lease);
    }
}

async fn open_idempotent_attached(
    core: &Core,
    store: &Store,
    client_id: &ClientId,
    idempotency_key: &str,
    attach: Attach,
    caller: Caller,
) -> Result<(SessionId, SessionLease), AttachRefusal> {
    for _ in 0..ATTACH_LEASE_ATTEMPTS {
        let session = open_idempotent_attach(
            core,
            store,
            client_id,
            idempotency_key,
            attach.clone(),
            caller,
        )
        .await?;
        if let Ok(lease) = core.attach_lease(&session).await {
            return Ok((session, lease));
        }
    }
    Err(AttachRefusal::Other(
        "session could not be leased for attach".to_string(),
    ))
}

fn validate_local_tcp_cwd(cwd: &std::path::Path) -> Result<(), String> {
    if cwd.as_os_str().is_empty() || cwd == std::path::Path::new("/") {
        return Err("local session directory cannot be empty or the root directory".to_owned());
    }
    let canonical = cwd
        .canonicalize()
        .map_err(|_| format!("session directory does not exist: {}", cwd.display()))?;
    if canonical.parent().is_none() || !canonical.is_dir() {
        return Err("session directory must be a non-root directory".to_owned());
    }
    let raw_str = cwd.to_string_lossy();
    let canon_str = canonical.to_string_lossy();
    if pled_harness_risk::is_protected_read(&raw_str)
        || pled_harness_risk::is_protected_read(&canon_str)
        || pled_harness_risk::is_never_attachable(&raw_str)
        || pled_harness_risk::is_never_attachable(&canon_str)
    {
        return Err("session directory holds protected secrets".to_owned());
    }
    Ok(())
}

/// Reload configuration and open the requested session; shutdown interrupts either step.
pub(super) async fn open(
    core: &Arc<Core>,
    control: &ServerControl,
    client_id: &ClientId,
    idempotency_key: Option<&str>,
    attach: Attach,
    origin: &ConnectionOrigin,
) -> Option<Result<(SessionId, SessionLease), AttachRefusal>> {
    let caller = match origin {
        ConnectionOrigin::LocalSocket => Caller::Local,
        ConnectionOrigin::LocalTcp(_) => {
            match &attach {
                Attach::New { cwd, .. } => {
                    if let Err(message) = validate_local_tcp_cwd(cwd) {
                        return Some(Err(AttachRefusal::Other(message)));
                    }
                }
                Attach::Latest { cwd } => {
                    if let Err(message) = validate_local_tcp_cwd(cwd) {
                        return Some(Err(AttachRefusal::Other(message)));
                    }
                }
                Attach::Resume { .. } => {}
            }
            // LocalTcp allows any valid non-root non-secret local cwd; core's Caller::Remote
            // check restricts ExternalRemote to existing workspaces or configured allowed_roots.
            Caller::Local
        }
        ConnectionOrigin::ExternalRemote(_) => {
            match &attach {
                Attach::New { cwd, .. } => {
                    if let Err(error) = core.authorize_remote_cwd(cwd).await {
                        return Some(Err(error.into()));
                    }
                }
                Attach::Latest { cwd } => {
                    if let Err(error) = core.authorize_remote_cwd(cwd).await {
                        return Some(Err(error.into()));
                    }
                }
                Attach::Resume { .. } => {}
            }
            Caller::Remote
        }
    };
    if control.config_stamp.check_changed(&control.paths) {
        let core = Arc::clone(core);
        let paths = control.paths.clone();
        let reload = tokio::task::spawn_blocking(move || match pled_harness_config::load(&paths) {
            Ok(cfg) => {
                let mut api_keys = std::collections::BTreeMap::new();
                for (id, pcfg) in &cfg.providers {
                    api_keys.insert(id.clone(), pled_harness_config::resolve_api_key(pcfg));
                }
                if let Err(error) = core.reload_config(cfg, &api_keys) {
                    log::warn!("config reload failed: {error}");
                }
            }
            Err(error) => log::warn!("config reload failed: {error}"),
        });
        tokio::pin!(reload);
        tokio::select! {
            biased;
            _ = control.shutdown.cancelled() => return None,
            result = &mut reload => {
                if let Err(error) = result {
                    log::warn!("config reload task failed: {error}");
                }
            }
        }
    }
    let open_session = async {
        if let Some(idempotency_key) = idempotency_key.filter(|key| !key.is_empty())
            && matches!(&attach, Attach::New { .. } | Attach::Latest { .. })
        {
            open_idempotent_attached(
                core,
                &control.attach_store,
                client_id,
                idempotency_key,
                attach,
                caller,
            )
            .await
        } else {
            core.open_attached_from(attach, caller)
                .await
                .map_err(AttachRefusal::from)
        }
    };
    tokio::pin!(open_session);
    tokio::select! {
        biased;
        _ = control.shutdown.cancelled() => None,
        result = &mut open_session => Some(result),
    }
}

#[cfg(test)]
#[path = "attach_tests.rs"]
mod attach_tests;
