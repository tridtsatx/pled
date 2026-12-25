//! The daemon link: a tokio runtime on its own thread, and the requests the UI makes of it.
//!
//! GPUI's executor is not a tokio reactor. One bounded FIFO hands events and replies to
//! the foreground task. Under pressure a burst of streaming output costs one snapshot.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use pled_harness_client::{Client, ClientError, ClientEvent, ClientEventContext, EventReceiver};
use pled_harness_remote_client::{self as remote, PairingCode, RemoteClientError};
use pled_harness_types::{
    AgentId, Attach, Effort, Event, Mode, ModelInfo, ModelRoute, PermissionDecision, PermissionId,
    ProviderAuthInfo, QuestionAnswer, QuestionId, Reply, Request, SessionId, SessionMeta,
    SessionSearchHit, SessionSnapshot, TranscriptItem,
};
use tokio::runtime::{Builder, Handle};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;

use crate::hosts::next_message_id;
use crate::phone::{Phone, Prompt};

#[cfg(test)]
#[path = "net_tests.rs"]
mod net_tests;

const CAPACITY: usize = 32;
const RELIABLE_RESERVE: usize = 8;
type Sender = mpsc::Sender<(u64, NetMsg)>;
pub type Messages = mpsc::Receiver<(u64, NetMsg)>;

/// How many recent sessions the list asks for.
const SESSION_LIMIT: u32 = 50;
/// How long closing the runtime waits for tasks that are still running.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(1);

/// All replies, including those from concurrent requests, travel with their link generation.
#[allow(clippy::large_enum_variant)]
pub enum NetMsg {
    /// Pairing or resuming finished; on success the client's events follow as `Client`.
    Linked(Result<Arc<Client>, String>),
    Client(ClientEvent),
    CatchUp(Arc<ClientEventContext>),
    LinkEnded,
    Sessions(Result<Vec<SessionMeta>, String>),
    SessionSearch {
        query: String,
        result: Result<Vec<SessionSearchHit>, String>,
    },
    SessionCloned(Result<SessionMeta, String>),
    SessionRenamed(Result<SessionMeta, String>),
    SessionArchived(Result<SessionMeta, String>),
    Attached {
        token: u64,
        result: Result<SessionSnapshot, String>,
    },
    Snapshot(Result<SessionSnapshot, String>),
    History {
        session: Option<SessionId>,
        result: Result<(Vec<TranscriptItem>, bool), String>,
    },
    /// A message the user sent; `Err` carries the refusal and the text to give back.
    Sent {
        text: String,
        result: Result<(), String>,
    },
    PermissionAnswered {
        permission: PermissionId,
        result: Result<(), String>,
    },
    /// The answer to a question; on `Err` the typed text (if any) goes back to the composer.
    QuestionAnswered {
        question: QuestionId,
        typed: Option<String>,
        result: Result<(), String>,
    },
    AuthList(Result<Vec<ProviderAuthInfo>, String>),
    ApiKeySaved(Result<Vec<ProviderAuthInfo>, String>),
    LoginStarted {
        provider: String,
        result: Result<(), String>,
    },
    LoginCancelled {
        provider: String,
        result: Result<(), String>,
    },
    ModelsList(Result<Vec<ModelInfo>, String>),
    ModelSet(Result<(), String>),
    EffortSet(Result<(), String>),
    ModeSet(Result<(), String>),
    Interrupted(Result<(), String>),
    Detached(Result<(), String>),
}

/// Builds a `Request::UserMessage` with an idempotency `message_id`.
pub fn build_user_message(text: String, message_id: String) -> Request {
    Request::UserMessage {
        text,
        images: Vec::new(),
        message_id: Some(message_id),
        attachments: Vec::new(),
        files: Vec::new(),
    }
}

pub struct Net {
    handle: Handle,
    tx: Sender,
    tasks: JoinSet<()>,
    pub(crate) phone: Arc<dyn Phone>,
    pub(crate) link: u64,
    pub(crate) submissions: usize,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Net {
    pub fn start(phone: Arc<dyn Phone>) -> std::io::Result<(Self, Messages)> {
        let (handle_tx, handle_rx) = std_mpsc::sync_channel(1);
        let (stop, stopped) = oneshot::channel::<()>();
        let thread = thread::Builder::new()
            .name("pled-net".into())
            .spawn(move || {
                let runtime = match Builder::new_current_thread().enable_all().build() {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        let _ = handle_tx.send(Err(error));
                        return;
                    }
                };
                let _ = handle_tx.send(Ok(runtime.handle().clone()));
                runtime.block_on(async {
                    let _ = stopped.await;
                });
                runtime.shutdown_timeout(SHUTDOWN_TIMEOUT);
            })?;
        let handle = handle_rx
            .recv()
            .map_err(|_| std::io::Error::other("the net thread ended before it started"))??;
        let (tx, rx) = mpsc::channel(CAPACITY);
        Ok((
            Self {
                handle,
                tx,
                tasks: JoinSet::new(),
                phone,
                link: 0,
                submissions: 0,
                stop: Some(stop),
                thread: Some(thread),
            },
            rx,
        ))
    }

    fn spawn(&mut self, task: impl Future<Output = NetMsg> + Send + 'static) {
        while self.tasks.try_join_next().is_some() {}
        let tx = self.tx.clone();
        let link = self.link;
        self.tasks.spawn_on(
            async move {
                let _ = tx.send((link, task.await)).await;
            },
            &self.handle,
        );
    }

    /// Stop the event pump, pending dials and every request holding an Arc<Client>.
    /// The last Client drop cancels its reconnect loop.
    pub fn disconnect(&mut self) {
        self.link += 1;
        self.submissions = 0;
        self.tasks.abort_all();
        while self.tasks.try_join_next().is_some() {}
        self.phone.monitor(false);
    }

    pub fn pair(&mut self, state_dir: PathBuf, code: PairingCode, device: String) {
        self.dial(state_dir, Some((code, device)));
    }

    pub fn connect(&mut self, state_dir: PathBuf) {
        self.dial(state_dir, None);
    }

    fn dial(&mut self, state_dir: PathBuf, pair: Option<(PairingCode, String)>) {
        self.disconnect();
        let phone = self.phone.clone();
        let delivery = Delivery::new(self.link, self.tx.clone());
        self.tasks.spawn_on(
            async move {
                let linked = match pair {
                    Some((code, name)) => {
                        remote::pair_protected(
                            &state_dir,
                            &code,
                            &name,
                            crate::APP_VERSION,
                            phone.as_ref(),
                            delivery.gate.clone(),
                        )
                        .await
                    }
                    None => {
                        remote::connect_protected(
                            &state_dir,
                            crate::APP_VERSION,
                            phone.as_ref(),
                            delivery.gate.clone(),
                        )
                        .await
                    }
                };
                pump(linked, delivery, phone.as_ref()).await;
            },
            &self.handle,
        );
    }

    pub fn list_sessions(&mut self, client: Arc<Client>) {
        self.spawn(async move {
            NetMsg::Sessions(
                client
                    .list_sessions(SESSION_LIMIT, None)
                    .await
                    .map_err(|error| error.to_string()),
            )
        });
    }

    pub fn search_sessions(&mut self, client: Arc<Client>, query: String, limit: u32) {
        self.spawn(async move {
            let reply = client
                .request(Request::SearchSessions {
                    query: query.clone(),
                    limit,
                    cwd: None,
                })
                .await;
            let result = match reply {
                Ok(Reply::SessionSearch {
                    hits, failed: None, ..
                }) => Ok(hits),
                Ok(Reply::SessionSearch {
                    failed: Some(reason),
                    ..
                }) => Err(reason),
                other => Err(refusal(other).unwrap_or_else(|| "search failed".to_string())),
            };
            NetMsg::SessionSearch { query, result }
        });
    }

    pub fn clone_session(&mut self, client: Arc<Client>, session: SessionId, name: Option<String>) {
        self.spawn(async move {
            NetMsg::SessionCloned(
                client
                    .clone_session(session, None, false, name)
                    .await
                    .map_err(|error| error.to_string()),
            )
        });
    }

    pub fn rename_session(
        &mut self,
        client: Arc<Client>,
        session: SessionId,
        name: Option<String>,
    ) {
        self.spawn(async move {
            let reply = client
                .request(Request::RenameSession { session, name })
                .await;
            let result = match reply {
                Ok(Reply::SessionRenamed { meta }) => Ok(meta),
                other => Err(refusal(other).unwrap_or_else(|| "rename failed".to_string())),
            };
            NetMsg::SessionRenamed(result)
        });
    }

    pub fn archive_session(&mut self, client: Arc<Client>, session: SessionId, archived: bool) {
        self.spawn(async move {
            let reply = client
                .request(Request::ArchiveSession { session, archived })
                .await;
            let result = match reply {
                Ok(Reply::SessionArchived { meta }) => Ok(meta),
                other => Err(refusal(other).unwrap_or_else(|| "archive failed".to_string())),
            };
            NetMsg::SessionArchived(result)
        });
    }

    /// Opens a session and narrows the event stream to the main agent: a phone shows no
    /// subagent output, so the daemon need not send it.
    pub fn attach(&mut self, client: Arc<Client>, token: u64, attach: Attach) {
        let phone = self.phone.clone();
        self.spawn(async move {
            let attached = async {
                let snapshot = client.switch_session(attach).await?;
                pending(&snapshot, phone.as_ref());
                client
                    .ok(Request::Subscribe {
                        agents: vec![AgentId::main()],
                        all: false,
                    })
                    .await?;
                Ok::<_, ClientError>(snapshot)
            }
            .await;
            NetMsg::Attached {
                token,
                result: attached.map_err(|error| error.to_string()),
            }
        });
    }

    pub fn detach(&mut self, client: Arc<Client>) {
        self.spawn(
            async move { NetMsg::Detached(accepted(client.request(Request::Detach).await)) },
        );
    }

    pub fn snapshot(&mut self, client: Arc<Client>) {
        let phone = self.phone.clone();
        self.spawn(async move {
            let reply = client.request(Request::GetSnapshot).await;
            NetMsg::Snapshot(match reply {
                Ok(Reply::Snapshot(snapshot)) => {
                    pending(&snapshot, phone.as_ref());
                    Ok(snapshot)
                }
                other => Err(refusal(other).unwrap_or_else(|| "no snapshot".to_string())),
            })
        });
    }

    pub fn get_history(
        &mut self,
        client: Arc<Client>,
        session: Option<SessionId>,
        before_seq: Option<u64>,
        limit: u32,
    ) {
        self.spawn(async move {
            let reply = client
                .request(Request::GetHistory {
                    agent: AgentId::main(),
                    before_seq,
                    limit,
                })
                .await;
            let result = match reply {
                Ok(Reply::History {
                    items, has_more, ..
                }) => Ok((items, has_more)),
                other => Err(refusal(other).unwrap_or_else(|| "history unavailable".to_string())),
            };
            NetMsg::History { session, result }
        });
    }

    pub fn send(&mut self, client: Arc<Client>, text: String) {
        let message_id = next_message_id();
        self.submissions += 1;
        self.spawn(async move {
            let request = build_user_message(text.clone(), message_id);
            let result = accepted(client.request(request).await);
            NetMsg::Sent { text, result }
        });
    }

    pub fn interrupt(&mut self, client: Arc<Client>) {
        self.submissions += 1;
        self.spawn(async move {
            NetMsg::Interrupted(accepted(client.request(Request::Interrupt).await))
        });
    }

    pub fn answer_permission(
        &mut self,
        client: Arc<Client>,
        permission: PermissionId,
        decision: PermissionDecision,
    ) {
        self.submissions += 1;
        self.spawn(async move {
            let request = Request::PermissionReply {
                permission: permission.clone(),
                decision,
                reason: None,
            };
            let result = accepted(client.request(request).await);
            NetMsg::PermissionAnswered { permission, result }
        });
    }

    pub fn answer_question(
        &mut self,
        client: Arc<Client>,
        question: QuestionId,
        answer: QuestionAnswer,
    ) {
        self.submissions += 1;
        self.spawn(async move {
            let typed = answer.free_text.clone();
            let request = Request::AnswerQuestion {
                question: question.clone(),
                answer,
            };
            let result = accepted(client.request(request).await);
            NetMsg::QuestionAnswered {
                question,
                typed,
                result,
            }
        });
    }

    pub fn list_auth(&mut self, client: Arc<Client>) {
        self.spawn(async move {
            let reply = client.request(Request::ListAuth).await;
            let result = match reply {
                Ok(Reply::AuthStatus { providers }) => Ok(providers),
                other => Err(refusal(other).unwrap_or_else(|| "auth unavailable".to_string())),
            };
            NetMsg::AuthList(result)
        });
    }

    pub fn set_api_key(&mut self, client: Arc<Client>, provider: String, key: String) {
        self.spawn(async move {
            let reply = client
                .request(Request::SetApiKey {
                    provider,
                    key,
                    new_account: false,
                    extra: BTreeMap::new(),
                })
                .await;
            let result = match reply {
                Ok(Reply::AuthStatus { providers }) => Ok(providers),
                other => Err(refusal(other).unwrap_or_else(|| "could not save key".to_string())),
            };
            NetMsg::ApiKeySaved(result)
        });
    }

    pub fn login(&mut self, client: Arc<Client>, provider: String) {
        self.spawn(async move {
            let result = accepted(
                client
                    .request(Request::Login {
                        provider: provider.clone(),
                    })
                    .await,
            );
            NetMsg::LoginStarted { provider, result }
        });
    }

    pub fn cancel_login(&mut self, client: Arc<Client>, provider: String) {
        self.spawn(async move {
            let result = accepted(
                client
                    .request(Request::CancelLogin {
                        provider: provider.clone(),
                    })
                    .await,
            );
            NetMsg::LoginCancelled { provider, result }
        });
    }

    pub fn list_models(&mut self, client: Arc<Client>) {
        self.spawn(async move {
            NetMsg::ModelsList(
                client
                    .list_models()
                    .await
                    .map_err(|error| error.to_string()),
            )
        });
    }

    pub fn refresh_models(&mut self, client: Arc<Client>) {
        self.spawn(async move {
            let reply = client.request(Request::RefreshModels).await;
            let result = match reply {
                Ok(Reply::Models { models }) => Ok(models),
                other => Err(refusal(other).unwrap_or_else(|| "model refresh failed".to_string())),
            };
            NetMsg::ModelsList(result)
        });
    }

    pub fn set_model(&mut self, client: Arc<Client>, route: ModelRoute) {
        self.spawn(async move {
            NetMsg::ModelSet(accepted(client.request(Request::SetModel(route)).await))
        });
    }

    pub fn set_effort(&mut self, client: Arc<Client>, effort: Effort) {
        self.spawn(async move {
            NetMsg::EffortSet(accepted(
                client.request(Request::SetEffort { effort }).await,
            ))
        });
    }

    pub fn set_mode(&mut self, client: Arc<Client>, mode: Mode) {
        self.spawn(async move {
            NetMsg::ModeSet(accepted(client.request(Request::SetMode { mode }).await))
        });
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Delivery {
    link: u64,
    tx: Sender,
    gate: remote::ReadGate,
    /// Only the queued marker holds a strong reference. Once folded, the next gap
    /// needs another snapshot, even if the UI is still slow.
    catch_up: Weak<ClientEventContext>,
}

impl Delivery {
    fn new(link: u64, tx: Sender) -> Self {
        Self {
            link,
            tx,
            catch_up: Weak::new(),
            gate: remote::ReadGate::default(),
        }
    }

    async fn send(&self, message: NetMsg) -> bool {
        let _pause = (self.tx.capacity() == 0).then(|| self.gate.pause());
        self.tx.send((self.link, message)).await.is_ok()
    }

    async fn forward(&mut self, event: ClientEvent) -> bool {
        if let ClientEvent::Event { context, event, .. } = &event {
            let ui_global = matches!(
                event,
                Event::ModelsUpdated { .. } | Event::LoginProgress { .. } | Event::AuthUpdated(_)
            );
            if (event.is_global() && !ui_global) || matches!(event, Event::ReasoningDelta { .. }) {
                // Other global status and reasoning have no phone rows or prompt notifications.
                return true;
            }
            if self.tx.capacity() <= RELIABLE_RESERVE
                && matches!(
                    event,
                    Event::TextDelta { .. } | Event::ToolOutput { .. } | Event::SessionUpdated(_)
                )
            {
                if self.catch_up.upgrade().as_deref() == Some(context) {
                    return true;
                }
                let context = Arc::new(context.clone());
                self.catch_up = Arc::downgrade(&context);
                return self.send(NetMsg::CatchUp(context)).await;
            }
        }
        // Exactly one producer awaits capacity, never one spawned task per event.
        self.send(NetMsg::Client(event)).await
    }
}

fn prompt(event: &ClientEvent) -> Option<Prompt> {
    if let ClientEvent::Event { event, .. } = event {
        if matches!(event, Event::PermissionRequested(_)) {
            return Some(Prompt::Permission);
        }
        if matches!(event, Event::QuestionAsked(_)) {
            return Some(Prompt::Question);
        }
    }
    None
}

fn pending(snapshot: &SessionSnapshot, phone: &dyn Phone) {
    if !snapshot.pending_permissions.is_empty() {
        phone.alert(Prompt::Permission);
    }
    if !snapshot.pending_questions.is_empty() {
        phone.alert(Prompt::Question);
    }
}

async fn pump(
    linked: Result<(Client, EventReceiver), RemoteClientError>,
    mut delivery: Delivery,
    phone: &dyn Phone,
) {
    let (client, mut events) = match linked {
        Ok(pair) => pair,
        Err(error) => {
            let message = crate::pairing::issue(&error)
                .map_or_else(|| error.to_string(), |issue| phone.pairing_error(issue));
            delivery.send(NetMsg::Linked(Err(message))).await;
            return;
        }
    };
    if !delivery.send(NetMsg::Linked(Ok(Arc::new(client)))).await {
        return;
    }
    while let Some(event) = events.recv().await {
        // Notification delivery must not depend on the next GPUI frame.
        if let Some(kind) = prompt(&event) {
            phone.alert(kind);
        }
        if let ClientEvent::Snapshot { snapshot, .. } = &event {
            pending(snapshot, phone);
        }
        if !delivery.forward(event).await {
            return;
        }
    }
    delivery.send(NetMsg::LinkEnded).await;
}

/// The text of a refused request: a transport failure or the daemon's own refusal.
fn refusal(reply: Result<Reply, ClientError>) -> Option<String> {
    match reply {
        Ok(Reply::Error { message }) => Some(message),
        Ok(Reply::NoModel) => Some("no model is configured on your computer".to_string()),
        Ok(_) => None,
        Err(error) => Some(error.to_string()),
    }
}

/// `Ok` when the daemon took the request, else the reason it did not.
fn accepted(reply: Result<Reply, ClientError>) -> Result<(), String> {
    refusal(reply).map_or(Ok(()), Err)
}
