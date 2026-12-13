//! Session management and execution for Pled Harness ACP.

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::{Mutex, Notify, RwLock, broadcast, mpsc, watch};
use tokio::task::JoinHandle;

use agent_client_protocol::Client as AcpClient;
use agent_client_protocol::v1::schema::{
    CancelNotification, CloseSessionRequest, CloseSessionResponse, ConfigOptionUpdate,
    ListSessionsRequest, ListSessionsResponse, LoadSessionRequest, LoadSessionResponse,
    NewSessionRequest, NewSessionResponse, PromptRequest, PromptResponse, ResumeSessionRequest,
    ResumeSessionResponse, SessionConfigOption, SessionId as AcpSessionId, SessionInfo,
    SessionNotification, SessionUpdate, SetSessionConfigOptionRequest,
    SetSessionConfigOptionResponse, SetSessionModeRequest, SetSessionModeResponse,
    StopReason as AcpStopReason,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use pled_harness_client::{
    Client, ClientError, ClientEvent, ClientEventContext, ClientOptions, EventReceiver,
};
use pled_harness_types::ids::{
    AgentId, ClientId, PermissionId, QuestionId, SessionId as HarnessSessionId, TurnId,
};
use pled_harness_types::model::ModelInfo;
use pled_harness_types::protocol::{Event, Reply, Request, SessionSnapshot};
use pled_harness_types::state::{AgentStatus, Mode, PermissionDecision, PermissionRequest, Plan};
use pled_harness_types::{Attach, Question};

use crate::commands::{self, Command};
use crate::config_options::{
    self, ConfigOptionCaps, SessionConfigState, apply_config_value, session_config_options,
};
use crate::error::AcpError;
use crate::mapping::{
    MappingState, event_to_session_updates, modes_state, permission_request_to_acp,
    permission_response_to_decision, plan_to_acp, prompt_content_to_parts, session_id_from_acp,
    session_id_to_acp, transcript_item_to_session_updates, turn_stop_to_stop_reason,
};

mod admission;
mod cancellation;
mod events;
mod handlers;
mod history;
mod permissions;
mod prompt;
mod pump;
mod registry;
mod requests;
#[path = "session_commands.rs"]
mod session_commands;
#[path = "session_questions.rs"]
mod session_questions;
#[cfg(test)]
#[path = "session_tests.rs"]
mod session_tests;

use admission::PromptEventState;
use events::handle_prompt_snapshot;
use history::replay_history_pages;
use permissions::handle_permissions_at_generation;
use pump::{EventPumpState, spawn_event_pump};
use requests::{
    expect_session_ok, request_prompt_snapshot_with_retry, send_session_ok,
    send_session_ok_with_retry,
};
use session_questions::handle_questions_at_generation;

const EVENT_CHANNEL_CAPACITY: usize = 256;
const INITIAL_TRANSCRIPT_LIMIT: usize = 1024;
const SESSION_REQUEST_MAX_ATTEMPTS: usize = 3;
const RECONNECT_CONTEXT_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, Default)]
struct InitialSnapshotState {
    turn_active: bool,
    pending_permissions: Vec<PermissionRequest>,
    pending_questions: Vec<Question>,
    plan: Plan,
    snapshot_seq: u64,
    transcript_floor: u64,
    transcript_items: Vec<(u64, String, bool)>,
    transcript_seen: Vec<u64>,
    transcript_tool_statuses: Vec<(u64, pled_harness_types::ToolStatus)>,
}

impl From<&SessionSnapshot> for InitialSnapshotState {
    fn from(snapshot: &SessionSnapshot) -> Self {
        Self {
            turn_active: snapshot.turn_active,
            pending_permissions: snapshot.pending_permissions.clone(),
            pending_questions: snapshot.pending_questions.clone(),
            plan: snapshot.plan.clone(),
            snapshot_seq: snapshot.seq,
            transcript_floor: snapshot
                .transcript
                .iter()
                .filter(|item| item.agent.is_main())
                .map(|item| item.seq)
                .max()
                .unwrap_or(0),
            transcript_seen: snapshot
                .transcript
                .iter()
                .filter(|item| item.agent.is_main())
                .rev()
                .take(INITIAL_TRANSCRIPT_LIMIT)
                .map(|item| item.seq)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect(),
            transcript_tool_statuses: snapshot
                .transcript
                .iter()
                .filter(|item| item.agent.is_main())
                .rev()
                .take(INITIAL_TRANSCRIPT_LIMIT)
                .filter_map(|item| match &item.kind {
                    pled_harness_types::TranscriptKind::ToolCall { status, .. } => {
                        Some((item.seq, *status))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect(),
            transcript_items: snapshot
                .transcript
                .iter()
                .filter(|item| item.agent.is_main())
                .rev()
                .take(INITIAL_TRANSCRIPT_LIMIT)
                .filter_map(|item| match &item.kind {
                    pled_harness_types::TranscriptKind::Assistant { text, complete }
                    | pled_harness_types::TranscriptKind::Reasoning { text, complete } => Some((
                        item.seq,
                        if *complete {
                            String::new()
                        } else {
                            text.clone()
                        },
                        *complete,
                    )),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect(),
        }
    }
}

struct ResumeResult {
    session: Arc<SessionState>,
    snapshot: Option<SessionSnapshot>,
    config_options: Option<Vec<SessionConfigOption>>,
}

struct PromptSnapshot<'a> {
    context: ClientEventContext,
    snapshot: &'a SessionSnapshot,
    acp_session_id: &'a AcpSessionId,
    generation: u64,
}

struct PromptEventInput<'a, Reply> {
    cx: &'a ConnectionTo<AcpClient>,
    acp_session_id: &'a AcpSessionId,
    event_state: &'a mut PromptEventState,
    mapping_state: &'a mut MappingState,
    reply: &'a mut Reply,
    generation: u64,
    allow_completion: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CancellationOutcome {
    Pending,
    Acknowledged,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CancellationStatus {
    generation: u64,
    outcome: CancellationOutcome,
}

/// An active session connected to the Pled Harness daemon.
pub struct SessionState {
    pub id: HarnessSessionId,
    pub client: Arc<Client>,
    pub events: broadcast::Sender<ClientEvent>,
    event_task: JoinHandle<()>,
    event_pump: Arc<EventPumpState>,
    prompt_events: Mutex<mpsc::Receiver<ClientEvent>>,
    prompt_lock: Mutex<()>,
    context: Mutex<ClientEventContext>,
    initial_snapshot: Mutex<Option<InitialSnapshotState>>,
    mapping_state: Mutex<MappingState>,
    handled_permissions: Mutex<HashSet<PermissionId>>,
    /// Questions already put to the client, so a snapshot that still lists
    /// one does not ask it twice. Same lifetime as `handled_permissions`.
    handled_questions: Mutex<HashSet<QuestionId>>,
    /// Session working directory; tool paths are relative to it.
    cwd: PathBuf,
    fatal_error: std::sync::Mutex<Option<String>>,
    /// Last known meta + model catalog backing the ACP config options.
    pub config: Mutex<SessionConfigState>,
    /// Config-option features the client advertised at initialize.
    pub config_caps: ConfigOptionCaps,
    submission_lock: Mutex<()>,
    closed: AtomicBool,
    cancellation_active: AtomicBool,
    cancellation_generation: AtomicU64,
    cancellation_tx: watch::Sender<CancellationStatus>,
}

impl Drop for SessionState {
    fn drop(&mut self) {
        self.event_task.abort();
    }
}

impl SessionState {
    fn new(
        id: HarnessSessionId,
        context: ClientEventContext,
        client: Client,
        events: EventReceiver,
        initial_snapshot: InitialSnapshotState,
        config: SessionConfigState,
        config_caps: ConfigOptionCaps,
    ) -> Self {
        let (event_sender, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let (prompt_sender, prompt_receiver) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let (event_task, event_pump) = spawn_event_pump(
            events,
            event_sender.clone(),
            prompt_sender,
            id.clone(),
            context.clone(),
        );
        let cwd = config.meta.cwd.clone();
        let mut mapping_state = MappingState::with_cwd(cwd.clone());
        mapping_state.seed_transcript_with_seen(
            initial_snapshot.transcript_floor,
            &initial_snapshot.transcript_items,
            &initial_snapshot.transcript_seen,
        );
        mapping_state.seed_tool_statuses(&initial_snapshot.transcript_tool_statuses);
        Self {
            id,
            client: Arc::new(client),
            events: event_sender,
            event_task,
            event_pump,
            prompt_events: Mutex::new(prompt_receiver),
            prompt_lock: Mutex::new(()),
            context: Mutex::new(context),
            initial_snapshot: Mutex::new(Some(initial_snapshot)),
            mapping_state: Mutex::new(mapping_state),
            handled_permissions: Mutex::new(HashSet::new()),
            handled_questions: Mutex::new(HashSet::new()),
            cwd,
            fatal_error: std::sync::Mutex::new(None),
            config: Mutex::new(config),
            config_caps,
            submission_lock: Mutex::new(()),
            closed: AtomicBool::new(false),
            cancellation_active: AtomicBool::new(false),
            cancellation_generation: AtomicU64::new(0),
            cancellation_tx: watch::channel(CancellationStatus {
                generation: 0,
                outcome: CancellationOutcome::Pending,
            })
            .0,
        }
    }

    fn cancellation_generation(&self) -> u64 {
        self.cancellation_generation.load(Ordering::Acquire)
    }

    fn set_fatal_error(&self, error: String) {
        *self
            .fatal_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(error);
    }

    fn fatal_error(&self) -> Option<String> {
        self.fatal_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn is_usable(&self) -> bool {
        if self.closed.load(Ordering::Acquire)
            || self.event_pump.attach_failed.load(Ordering::Acquire)
            || self.event_pump.closed.load(Ordering::Acquire)
        {
            return false;
        }
        let context = self.client.event_context();
        context.session.as_ref() == Some(&self.id)
            || (!self.client.is_connected() && context.session.is_none())
    }

    /// Whether a prompt turn is in flight. `run_prompt` holds the event-stream
    /// lock for the whole turn, so the lock itself is the marker; there is no
    /// separate flag that could drift out of sync with it.
    pub fn is_busy(&self) -> bool {
        self.prompt_lock.try_lock().is_err()
    }
}

/// Manages active ACP sessions connected to the Pled Harness daemon.
///
/// Memory cap: holds at most `MAX_SESSIONS` (64) concurrent sessions in memory.
/// Invalidation: `order` is a true LRU queue — a session moves to the back both
/// when it is inserted and when it is looked up — and the least recently used
/// idle session is dropped once the cap is reached.
/// Cleanup: Dropping `SessionState` drops the `Client`, closing the socket connection.
pub struct SessionManager {
    client_opts: ClientOptions,
    sessions: RwLock<HashMap<HarnessSessionId, Arc<SessionState>>>,
    closed_sessions: Mutex<HashSet<HarnessSessionId>>,
    order: Mutex<VecDeque<HarnessSessionId>>,
    resume_lock: Mutex<()>,
    max_sessions: usize,
    /// `session.config_options` advertised at initialize: when false, session
    /// responses carry `modes` only and the model catalog is never fetched.
    config_options_supported: AtomicBool,
    /// `config_options.boolean` sub-capability: controls whether the ZDR
    /// option is emitted as a toggle or a two-value select.
    boolean_options_supported: AtomicBool,
}
