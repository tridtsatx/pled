//! `RcEngine`: coarse-grained UniFFI object owning a Tokio runtime, active client, and event
//! forwarder task.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use pled_harness_client::{Client, ClientError, EventReceiver};
use pled_harness_config::Paths;
use pled_harness_remote_client::hosts::default_device_name;
use pled_harness_remote_client::{
    PairingCode, ReadGate, code_in, connect_protected, pair_protected,
};
use pled_harness_types::model::{Effort, ModelRoute};
use pled_harness_types::state::Mode;
use pled_harness_types::{
    AgentId, Attach, Attachment, PROTOCOL_VERSION, PermissionId, QuestionId, Reply, Request,
    SessionId,
};
use tokio::runtime::Runtime;
use tokio::sync::RwLock;
use tokio::task::JoinHandle;

use crate::convert::{
    from_permission_decision, from_question_answer, map_client_err, map_remote_client_err,
    snapshot_status_str, to_auth_info, to_model_info, to_session_meta, to_snapshot,
    to_transcript_item,
};
use crate::helpers::{forward_events, load_host_identity, unexpected, upload_bytes};
use crate::hosts::{
    VaultAdapter, host_info, list_hosts as list_saved_hosts, load_machine_name, remove_host_dir,
    resolve_existing_host, resolve_pair_target, sanitize_machine_name, save_machine_name,
};
use crate::types::{
    KeyVault, RcAttachment, RcAuthInfo, RcConnectionState, RcError, RcEventListener, RcHistoryPage,
    RcHostInfo, RcModelInfo, RcPermissionDecision, RcQuestionAnswer, RcSessionMeta, RcSnapshot,
    RcTaskInfo, RcTranscriptItem, RcUploadedFile,
};

struct ActiveSession {
    host_name: String,
    client: Client,
    forwarder: JoinHandle<()>,
}

const PING_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(uniffi::Object)]
pub struct RcEngine {
    runtime: Runtime,
    paths: Paths,
    vault: VaultAdapter,
    listener: Arc<dyn RcEventListener>,
    active: RwLock<Option<ActiveSession>>,
    connection: Arc<Mutex<RcConnectionState>>,
    session_statuses: Arc<Mutex<HashMap<String, String>>>,
}

#[uniffi::export]
impl RcEngine {
    #[uniffi::constructor]
    pub fn new(
        state_dir: String,
        vault: Box<dyn KeyVault>,
        listener: Box<dyn RcEventListener>,
    ) -> Result<Arc<Self>, RcError> {
        let state_dir = state_dir.trim();
        if state_dir.is_empty() {
            return Err(RcError::InvalidArgument {
                reason: "state_dir must not be empty".to_owned(),
            });
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .thread_name("pled-rc-ffi")
            .build()
            .map_err(|err| RcError::Unexpected {
                reason: format!("failed to start runtime: {err}"),
            })?;
        Ok(Arc::new(Self {
            runtime,
            paths: Paths::under(std::path::Path::new(state_dir)),
            vault: VaultAdapter(Arc::from(vault)),
            listener: Arc::from(listener),
            active: RwLock::new(None),
            connection: Arc::new(Mutex::new(RcConnectionState::Disconnected { reason: None })),
            session_statuses: Arc::new(Mutex::new(HashMap::new())),
        }))
    }

    pub fn protocol_version(&self) -> u32 {
        PROTOCOL_VERSION
    }

    pub fn list_hosts(&self) -> Result<Vec<RcHostInfo>, RcError> {
        list_saved_hosts(&self.paths, &self.vault)
    }

    pub fn pair_host(
        &self,
        code: String,
        device_name: String,
        label: Option<String>,
    ) -> Result<RcHostInfo, RcError> {
        let parsed =
            PairingCode::parse(&code_in(&code)).map_err(|err| RcError::InvalidArgument {
                reason: err.to_string(),
            })?;
        let target = resolve_pair_target(&self.paths, label.as_deref())?;
        let host_name = target.name().to_owned();
        let dev_name = if device_name.trim().is_empty() {
            default_device_name()
        } else {
            device_name.trim().to_owned()
        };
        self.set_connection(RcConnectionState::Connecting {
            host_name: host_name.clone(),
        });
        let version = env!("CARGO_PKG_VERSION").to_owned();
        let outcome: Result<RcHostInfo, RcError> = self.runtime.block_on(async {
            self.disconnect_inner().await;
            let (client, rx) = pair_protected(
                target.dir(),
                &parsed,
                &dev_name,
                &version,
                &self.vault,
                ReadGate::default(),
            )
            .await
            .map_err(map_remote_client_err)?;
            let identity = load_host_identity(&target, &self.vault)?;
            let machine_name = client
                .host_name()
                .and_then(|raw| sanitize_machine_name(&raw));
            if let Some(name) = &machine_name {
                save_machine_name(target.dir(), name);
            }
            let resolved_machine = machine_name.or_else(|| load_machine_name(target.dir()));
            self.install_active(
                host_name.clone(),
                target.dir().to_path_buf(),
                resolved_machine.clone(),
                client,
                rx,
            )
            .await;
            Ok(host_info(&host_name, &identity, resolved_machine))
        });
        if let Err(err) = &outcome {
            self.set_connection(RcConnectionState::Disconnected {
                reason: Some(err.to_string()),
            });
        }
        outcome
    }

    pub fn connect_host(&self, host_name: String) -> Result<RcHostInfo, RcError> {
        let target = resolve_existing_host(&self.paths, &host_name)?;
        let resolved_name = target.name().to_owned();
        self.set_connection(RcConnectionState::Connecting {
            host_name: resolved_name.clone(),
        });
        let version = env!("CARGO_PKG_VERSION").to_owned();
        let outcome: Result<RcHostInfo, RcError> = self.runtime.block_on(async {
            self.disconnect_inner().await;
            let (client, rx) =
                connect_protected(target.dir(), &version, &self.vault, ReadGate::default())
                    .await
                    .map_err(map_remote_client_err)?;
            let identity = load_host_identity(&target, &self.vault)?;
            let machine_name = client
                .host_name()
                .and_then(|raw| sanitize_machine_name(&raw));
            if let Some(name) = &machine_name {
                save_machine_name(target.dir(), name);
            }
            let resolved_machine = machine_name.or_else(|| load_machine_name(target.dir()));
            self.install_active(
                resolved_name.clone(),
                target.dir().to_path_buf(),
                resolved_machine.clone(),
                client,
                rx,
            )
            .await;
            Ok(host_info(&resolved_name, &identity, resolved_machine))
        });
        if let Err(err) = &outcome {
            self.set_connection(RcConnectionState::Disconnected {
                reason: Some(err.to_string()),
            });
        }
        outcome
    }

    pub fn disconnect(&self) -> Result<(), RcError> {
        self.runtime.block_on(self.disconnect_inner());
        self.set_connection(RcConnectionState::Disconnected { reason: None });
        Ok(())
    }

    pub fn remove_host(&self, host_name: String) -> Result<(), RcError> {
        let trimmed = host_name.trim().to_owned();
        self.runtime.block_on(async {
            let matches_active = self
                .active
                .read()
                .await
                .as_ref()
                .is_some_and(|session| session.host_name == trimmed);
            if matches_active {
                self.disconnect_inner().await;
                self.set_connection(RcConnectionState::Disconnected { reason: None });
            }
        });
        remove_host_dir(&self.paths, &trimmed)
    }

    pub fn check_connection(&self) -> Result<bool, RcError> {
        self.runtime.block_on(async {
            let (host_name, ping_ok) = {
                let guard = self.active.read().await;
                let Some(session) = guard.as_ref() else {
                    return Ok(false);
                };
                let ok = matches!(
                    session
                        .client
                        .request_with_timeout(Request::Ping, PING_TIMEOUT)
                        .await,
                    Ok(Reply::Pong)
                );
                (session.host_name.clone(), ok)
            };
            if ping_ok {
                return Ok(true);
            }
            self.reconnect_host_inner(&host_name).await?;
            Ok(true)
        })
    }

    pub fn list_sessions(
        &self,
        limit: u32,
        cwd: Option<String>,
    ) -> Result<Vec<RcSessionMeta>, RcError> {
        let sessions = self.runtime.block_on(async {
            let guard = self.active.read().await;
            let session = guard.as_ref().ok_or(RcError::NotConnected)?;
            session
                .client
                .list_sessions(limit, cwd.map(PathBuf::from))
                .await
                .map_err(map_client_err)
        })?;
        Ok(self.map_sessions_with_status(&sessions))
    }

    pub fn search_sessions(&self, query: String) -> Result<Vec<RcSessionMeta>, RcError> {
        let reply = self.request(Request::SearchSessions {
            query,
            limit: 0,
            cwd: None,
        })?;
        match reply {
            Reply::SessionSearch { hits, .. } => {
                let metas: Vec<_> = hits.into_iter().map(|hit| hit.meta).collect();
                Ok(self.map_sessions_with_status(&metas))
            }
            Reply::Error { message } => Err(RcError::Daemon { reason: message }),
            other => Err(unexpected("search_sessions", other)),
        }
    }

    pub fn create_session(&self, cwd: String) -> Result<RcSnapshot, RcError> {
        self.attach_with_recovery(Attach::New {
            cwd: PathBuf::from(cwd),
            model: None,
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
    }

    pub fn attach_session(&self, id: String) -> Result<RcSnapshot, RcError> {
        self.attach_with_recovery_window(
            Attach::Resume {
                session: SessionId::new(id),
            },
            None,
            None,
        )
    }

    pub fn attach_session_window(
        &self,
        id: String,
        history_limit: Option<u32>,
        after_item_seq: Option<u64>,
    ) -> Result<RcSnapshot, RcError> {
        self.attach_with_recovery_window(
            Attach::Resume {
                session: SessionId::new(id),
            },
            history_limit,
            after_item_seq,
        )
    }

    pub fn clone_session(
        &self,
        id: String,
        upto_item_seq: Option<u64>,
        exclusive: bool,
        name: Option<String>,
    ) -> Result<RcSessionMeta, RcError> {
        let meta = self.runtime.block_on(async {
            let guard = self.active.read().await;
            let session = guard.as_ref().ok_or(RcError::NotConnected)?;
            session
                .client
                .clone_session(SessionId::new(id), upto_item_seq, exclusive, name)
                .await
                .map_err(map_client_err)
        })?;
        Ok(self.map_session_with_status(&meta))
    }

    pub fn rename_session(
        &self,
        id: String,
        name: Option<String>,
    ) -> Result<RcSessionMeta, RcError> {
        match self.request(Request::RenameSession {
            session: SessionId::new(id),
            name,
        })? {
            Reply::SessionRenamed { meta } => Ok(self.map_session_with_status(&meta)),
            Reply::Error { message } => Err(RcError::Daemon { reason: message }),
            other => Err(unexpected("rename_session", other)),
        }
    }

    pub fn archive_session(&self, id: String, archived: bool) -> Result<RcSessionMeta, RcError> {
        match self.request(Request::ArchiveSession {
            session: SessionId::new(id),
            archived,
        })? {
            Reply::SessionArchived { meta } => Ok(self.map_session_with_status(&meta)),
            Reply::Error { message } => Err(RcError::Daemon { reason: message }),
            other => Err(unexpected("archive_session", other)),
        }
    }

    pub fn delete_session(&self, id: String) -> Result<(), RcError> {
        match self.request(Request::DeleteSession {
            session: SessionId::new(id),
        })? {
            Reply::SessionDeleted { .. } => Ok(()),
            Reply::Error { message } => Err(RcError::Daemon { reason: message }),
            other => Err(unexpected("delete_session", other)),
        }
    }

    pub fn load_older_history(
        &self,
        before_seq: Option<u64>,
        limit: u32,
    ) -> Result<Vec<RcTranscriptItem>, RcError> {
        Ok(self.load_older_history_page(before_seq, limit)?.items)
    }

    pub fn load_older_history_page(
        &self,
        before_seq: Option<u64>,
        limit: u32,
    ) -> Result<RcHistoryPage, RcError> {
        match self.request(Request::GetHistory {
            agent: AgentId::main(),
            before_seq,
            limit,
        })? {
            Reply::History {
                items, has_more, ..
            } => Ok(RcHistoryPage {
                items: items.iter().map(to_transcript_item).collect(),
                has_more,
            }),
            Reply::Error { message } => Err(RcError::Daemon { reason: message }),
            other => Err(unexpected("load_older_history_page", other)),
        }
    }

    pub fn send_message(
        &self,
        text: String,
        attachments: Vec<RcAttachment>,
        message_id: Option<String>,
    ) -> Result<(), RcError> {
        let encoded = attachments
            .into_iter()
            .map(|item| Attachment {
                mime: item.mime,
                data: base64::engine::general_purpose::STANDARD.encode(item.bytes),
                name: item.name,
            })
            .collect();
        self.ok(Request::UserMessage {
            text,
            images: Vec::new(),
            message_id,
            attachments: encoded,
            files: Vec::new(),
        })
    }

    pub fn upload_file(
        &self,
        name: String,
        _mime: String,
        bytes: Vec<u8>,
    ) -> Result<RcUploadedFile, RcError> {
        self.runtime.block_on(async {
            let guard = self.active.read().await;
            let session = guard.as_ref().ok_or(RcError::NotConnected)?;
            upload_bytes(&session.client, name, bytes).await
        })
    }

    pub fn interrupt(&self) -> Result<(), RcError> {
        self.ok(Request::Interrupt)
    }

    pub fn reply_permission(
        &self,
        request_id: String,
        decision: RcPermissionDecision,
        reason: Option<String>,
    ) -> Result<(), RcError> {
        self.ok(Request::PermissionReply {
            permission: PermissionId::new(request_id),
            decision: from_permission_decision(decision),
            reason,
        })
    }

    pub fn reply_question(
        &self,
        request_id: String,
        answers: RcQuestionAnswer,
    ) -> Result<(), RcError> {
        self.ok(Request::AnswerQuestion {
            question: QuestionId::new(request_id),
            answer: from_question_answer(answers),
        })
    }

    pub fn list_models(&self) -> Result<Vec<RcModelInfo>, RcError> {
        match self.request(Request::ListModels)? {
            Reply::Models { models } => Ok(models.iter().map(to_model_info).collect()),
            Reply::Error { message } => Err(RcError::Daemon { reason: message }),
            other => Err(unexpected("list_models", other)),
        }
    }

    pub fn refresh_models(&self) -> Result<Vec<RcModelInfo>, RcError> {
        match self.request(Request::RefreshModels)? {
            Reply::Models { models } => Ok(models.iter().map(to_model_info).collect()),
            Reply::Error { message } => Err(RcError::Daemon { reason: message }),
            other => Err(unexpected("refresh_models", other)),
        }
    }

    pub fn set_model(&self, provider: String, model: String) -> Result<(), RcError> {
        self.ok(Request::SetModel(ModelRoute::new(provider, model)))
    }

    pub fn set_effort(&self, effort: String) -> Result<(), RcError> {
        let parsed = Effort::parse(&effort).ok_or_else(|| RcError::InvalidArgument {
            reason: format!("unknown effort: {effort}"),
        })?;
        self.ok(Request::SetEffort { effort: parsed })
    }

    pub fn set_mode(&self, mode: String) -> Result<(), RcError> {
        let parsed = Mode::parse(&mode).ok_or_else(|| RcError::InvalidArgument {
            reason: format!("unknown mode: {mode}"),
        })?;
        self.ok(Request::SetMode { mode: parsed })
    }

    pub fn list_auth(&self) -> Result<Vec<RcAuthInfo>, RcError> {
        match self.request(Request::ListAuth)? {
            Reply::AuthStatus { providers } => Ok(providers.iter().map(to_auth_info).collect()),
            Reply::Error { message } => Err(RcError::Daemon { reason: message }),
            other => Err(unexpected("list_auth", other)),
        }
    }

    pub fn set_api_key(
        &self,
        provider: String,
        key: String,
        new_account: bool,
    ) -> Result<Vec<RcAuthInfo>, RcError> {
        match self.request(Request::SetApiKey {
            provider,
            key,
            new_account,
            extra: BTreeMap::new(),
        })? {
            Reply::AuthStatus { providers } => Ok(providers.iter().map(to_auth_info).collect()),
            Reply::Error { message } => Err(RcError::Daemon { reason: message }),
            other => Err(unexpected("set_api_key", other)),
        }
    }

    pub fn list_tasks(&self) -> Result<Vec<RcTaskInfo>, RcError> {
        Ok(self.get_snapshot()?.tasks)
    }

    pub fn get_snapshot(&self) -> Result<RcSnapshot, RcError> {
        match self.request(Request::GetSnapshot)? {
            Reply::Snapshot(snap) => Ok(to_snapshot(self.current_connection(), &snap)),
            Reply::Error { message } => Err(RcError::Daemon { reason: message }),
            other => Err(unexpected("get_snapshot", other)),
        }
    }
}

impl RcEngine {
    fn request(&self, req: Request) -> Result<Reply, RcError> {
        self.runtime.block_on(async {
            let guard = self.active.read().await;
            let session = guard.as_ref().ok_or(RcError::NotConnected)?;
            session.client.request(req).await.map_err(map_client_err)
        })
    }

    fn ok(&self, req: Request) -> Result<(), RcError> {
        self.runtime.block_on(async {
            let guard = self.active.read().await;
            let session = guard.as_ref().ok_or(RcError::NotConnected)?;
            session.client.ok(req).await.map_err(map_client_err)
        })
    }

    async fn reconnect_host_inner(&self, host_name: &str) -> Result<(), RcError> {
        let target = resolve_existing_host(&self.paths, host_name)?;
        let resolved_name = target.name().to_owned();
        self.disconnect_inner().await;
        self.set_connection(RcConnectionState::Reconnecting {
            host_name: resolved_name.clone(),
            attempt: 1,
        });
        let version = env!("CARGO_PKG_VERSION").to_owned();
        match connect_protected(target.dir(), &version, &self.vault, ReadGate::default())
            .await
            .map_err(map_remote_client_err)
        {
            Ok((client, rx)) => {
                let machine_name = client
                    .host_name()
                    .and_then(|raw| sanitize_machine_name(&raw));
                if let Some(name) = &machine_name {
                    save_machine_name(target.dir(), name);
                }
                let resolved_machine = machine_name.or_else(|| load_machine_name(target.dir()));
                self.install_active(
                    resolved_name,
                    target.dir().to_path_buf(),
                    resolved_machine,
                    client,
                    rx,
                )
                .await;
                Ok(())
            }
            Err(err) => {
                self.set_connection(RcConnectionState::Disconnected {
                    reason: Some(err.to_string()),
                });
                Err(err)
            }
        }
    }

    fn attach_with_recovery(&self, attach: Attach) -> Result<RcSnapshot, RcError> {
        self.attach_with_recovery_window(attach, None, None)
    }

    fn attach_with_recovery_window(
        &self,
        attach: Attach,
        history_limit: Option<u32>,
        after_item_seq: Option<u64>,
    ) -> Result<RcSnapshot, RcError> {
        let snap = self.runtime.block_on(async {
            let (host_name, first_err) = {
                let guard = self.active.read().await;
                let session = guard.as_ref().ok_or(RcError::NotConnected)?;
                match session
                    .client
                    .attach_with_window(attach.clone(), history_limit, after_item_seq)
                    .await
                {
                    Ok(snap) => {
                        let _ = session
                            .client
                            .ok(Request::Subscribe {
                                agents: vec![AgentId::main()],
                                all: false,
                            })
                            .await;
                        return Ok(snap);
                    }
                    Err(err) => (session.host_name.clone(), err),
                }
            };

            let should_reconnect = match &first_err {
                ClientError::Disconnected => true,
                ClientError::Timeout(_) => {
                    let guard = self.active.read().await;
                    match guard.as_ref() {
                        Some(session) => !matches!(
                            session
                                .client
                                .request_with_timeout(Request::Ping, PING_TIMEOUT)
                                .await,
                            Ok(Reply::Pong)
                        ),
                        None => true,
                    }
                }
                _ => false,
            };

            if !should_reconnect {
                return Err(map_client_err(first_err));
            }

            self.reconnect_host_inner(&host_name).await?;
            let guard = self.active.read().await;
            let session = guard.as_ref().ok_or(RcError::NotConnected)?;
            let snap = session
                .client
                .attach_with_window(attach, history_limit, None)
                .await
                .map_err(map_client_err)?;
            let _ = session
                .client
                .ok(Request::Subscribe {
                    agents: vec![AgentId::main()],
                    all: false,
                })
                .await;
            Ok(snap)
        })?;
        let status = snapshot_status_str(&snap);
        let session_id = snap.meta.id.as_str().to_owned();
        self.session_statuses
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(session_id.clone(), status.clone());
        self.listener.on_session_status(session_id, status);
        Ok(to_snapshot(self.current_connection(), &snap))
    }

    fn map_session_with_status(
        &self,
        meta: &pled_harness_types::state::SessionMeta,
    ) -> RcSessionMeta {
        let status = self
            .session_statuses
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(meta.id.as_str())
            .cloned();
        to_session_meta(meta, status.as_deref())
    }

    fn map_sessions_with_status(
        &self,
        sessions: &[pled_harness_types::state::SessionMeta],
    ) -> Vec<RcSessionMeta> {
        let statuses = self
            .session_statuses
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        sessions
            .iter()
            .map(|meta| {
                let status = statuses.get(meta.id.as_str()).map(String::as_str);
                to_session_meta(meta, status)
            })
            .collect()
    }

    async fn install_active(
        &self,
        host_name: String,
        host_dir: PathBuf,
        machine_name: Option<String>,
        client: Client,
        rx: EventReceiver,
    ) {
        self.set_connection(RcConnectionState::Connected {
            host_name: host_name.clone(),
            machine_name,
            daemon_version: String::new(),
        });
        let listener = Arc::clone(&self.listener);
        let state_host = host_name.clone();
        let host_name_handle = client.host_name_handle();
        let connection = Arc::clone(&self.connection);
        let session_statuses = Arc::clone(&self.session_statuses);
        let forwarder = self.runtime.spawn(async move {
            forward_events(
                state_host,
                host_dir,
                host_name_handle,
                rx,
                listener,
                connection,
                session_statuses,
            )
            .await;
        });
        *self.active.write().await = Some(ActiveSession {
            host_name,
            client,
            forwarder,
        });
    }

    async fn disconnect_inner(&self) {
        let previous = self.active.write().await.take();
        self.session_statuses
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        if let Some(session) = previous {
            session.forwarder.abort();
            session.client.close().await;
        }
    }

    fn current_connection(&self) -> RcConnectionState {
        self.connection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn set_connection(&self, state: RcConnectionState) {
        *self
            .connection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = state.clone();
        self.listener.on_connection_state(state);
    }
}
