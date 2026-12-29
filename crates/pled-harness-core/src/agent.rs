//! `Agent`: history, status and transcript bookkeeping for the main agent and each
//! subagent.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex, RwLock};

use pled_harness_tools::ToolRegistry;
use pled_harness_types::{AgentId, AgentInfo, AgentStatus, Effort, TurnId, TurnStop, Usage};
#[cfg(test)]
use pled_harness_types::{Message, Role};
use tokio_util::sync::CancellationToken;

use crate::inject::InjectionQueue;
use crate::transcript::TranscriptState;

pub(crate) mod external;
mod history;
mod live_usage;
mod observed;
mod tool_pairing;
mod transcript;
mod turn;
mod wire;

pub use history::History;
pub(crate) use history::MessageReservation;
pub(crate) use tool_pairing::{INTERRUPTED_TOOL_RESULT, SUMMARY_PREFIX, sanitize_tool_pairing};
pub(crate) use transcript::StreamItems;
pub use turn::{TurnGuard, TurnLock};

#[derive(Clone, Debug)]
pub(crate) struct TurnAdmission {
    pub(crate) message_id: String,
    pub(crate) turn: TurnId,
    pub(crate) stop: Option<TurnStop>,
    progressed: bool,
    cancelled: bool,
}

pub(crate) struct AdmissionFinish {
    pub(crate) message_id: String,
    pub(crate) terminal: bool,
}

#[derive(Default)]
struct TurnFenceState {
    current: Option<TurnId>,
    terminal: Option<TurnId>,
    terminal_error: Option<String>,
}

#[derive(Default)]
struct CancelledAdmissions {
    ids: HashSet<String>,
    order: VecDeque<String>,
}

#[cfg(test)]
thread_local! {
    pub(crate) static AFTER_TURN_PROBE: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
}

pub struct Agent {
    id: RwLock<Arc<AgentId>>,
    pub info: RwLock<AgentInfo>,
    pub history: Mutex<History>,
    pending_user_messages: Mutex<VecDeque<Arc<MessageReservation>>>,
    discarded_message_seqs: Mutex<HashSet<u64>>,
    admission_turn: Mutex<Option<TurnAdmission>>,
    cancelled_admissions: Mutex<CancelledAdmissions>,
    turn_fence: Mutex<TurnFenceState>,
    turn_usage: Mutex<Usage>,
    pub(crate) telemetry_route: Mutex<crate::telemetry::TurnRoute>,
    stream_usage: Mutex<Usage>,
    /// The part of `turn_usage` already folded into the session totals by the
    /// per-step updates (see `live_usage`); the turn's end adds only the rest.
    live_counted: Mutex<pled_harness_store::queries::UsageEntry>,
    pub injections: InjectionQueue,
    /// The subagent's side of `agent send` / `ask_parent` (see `rpc`).
    pub(crate) mailbox: crate::rpc::Mailbox,
    /// Bumped on compaction or clear to invalidate observations of the old history.
    compaction_generation: std::sync::atomic::AtomicU64,
    /// The provider's size of this agent's last request (see `observed`).
    observed_context: Mutex<Option<observed::Observation>>,
    /// Tools this agent may call (main: all; subagent: subset without `agent`).
    pub tools: RwLock<ToolRegistry>,
    /// Cancellation token of the running turn, if any. Bookkeeping for the
    /// interrupt paths — `is_running` derives from `turn_lock` instead, so the
    /// whole post-block counts as "running" and a racing `start_turn` can
    /// never observe a turn-ended-but-still-locked gap.
    pub cancel: Mutex<Option<CancellationToken>>,
    /// Set by `stop_agent`/`interrupt_all`/`close_session` BEFORE the token is
    /// cancelled; the unwinding turn reads it to keep `Stopped` and skip the
    /// finished-report path. Survives status flaps mid-unwind. Cleared by
    /// `Session::continue_agent`.
    pub stop_requested: std::sync::atomic::AtomicBool,
    /// The user interrupted this agent's turn and has not written since: work
    /// the agent left running (a backgrounded command, a monitor) is queued
    /// for the user's next turn instead of starting one. An interrupt is not
    /// undone by something that happens to finish afterwards.
    user_interrupted: std::sync::atomic::AtomicBool,
    /// Held while one of this agent's `[hooks]` commands runs. Calls of one
    /// step may run side by side; the user's hook scripts were written for
    /// one call at a time and may share files, so they still take turns.
    pub(crate) hook_lock: tokio::sync::Mutex<()>,
    turn_generation: std::sync::atomic::AtomicU64,
    /// The supervisor holds the turn through cleanup, `TurnEnded` and the post-block.
    pub turn_lock: TurnLock,
    pub(crate) message_write_lock: Arc<tokio::sync::Mutex<()>>,
    pub transcript: Mutex<TranscriptState>,
    /// The prompt a subagent was spawned with (persisted).
    pub prompt: RwLock<Option<String>>,
    /// History snapshot as it stood before the current turn began (for turn detach).
    pub history_before_turn: Mutex<Option<History>>,
    /// The dynamic system-prompt inputs, frozen until the history is next
    /// rewritten (see `prompt::frozen`). Rebuilt when the compaction
    /// generation moves, never at a turn boundary.
    pub(crate) frozen_prompt: Mutex<Option<Arc<crate::prompt::FrozenPrompt>>>,
    /// The prompt variant and edit format of the route this agent runs on, pinned so the
    /// prefix stays stable while the route does (see `profile`).
    pub(crate) profile_pin: Mutex<Option<crate::profile::ProfilePin>>,
    /// What the model has been told about the mode, the plan and the date
    /// (main agent only; see `state_update`).
    pub(crate) announced: Mutex<Option<crate::state_update::Announced>>,
    /// When this agent was created, monotonic. `None` for the main agent and for
    /// a subagent resumed on reopen, where there is no spawn to measure from.
    /// The turn loop needs it to report time-to-first-token, which is the one
    /// launch stage that belongs to neither the spawn path nor the turn alone.
    spawned_at: Mutex<Option<std::time::Instant>>,
    /// Fusion attribution for the running or last turn: which model each half
    /// ran on and what it cost. `None` when fusion is off — which is every
    /// agent in a session with no `[ui] fusion` pair. Replaced wholesale at
    /// turn start.
    pub fusion: Mutex<Option<crate::fusion::FusionTrace>>,
    /// Plan reminders sent for the current user message (main agent only;
    /// see `plan_reminder`). A detached agent keeps its copy and never reads it.
    pub(crate) plan_reminders: Mutex<crate::plan_reminder::Budget>,
    /// Model steps this subagent ran since it was spawned or last re-driven by
    /// a resume or a `continue` (cap `agents.max_turns`, checked in `run_turn`).
    steps: std::sync::atomic::AtomicU32,
    /// The last turn ended at `agents.max_turns`; taken by the report it ends with.
    step_capped: std::sync::atomic::AtomicBool,
    /// The last turn stopped after repeated no-op or identical calls; taken by its report.
    spin_stopped: std::sync::atomic::AtomicBool,
    /// `[context.idle]`: the last request's cached prefix and the one armed
    /// keep-warm / compaction deadline (main agent only, see `idle_cache`).
    pub(crate) idle: crate::idle_cache::IdleCache,
    /// The context economy's marks, hints and last request (see `economy`).
    pub(crate) economy: crate::economy::AgentEconomy,
    /// The last response's cache footprint, compared with the next one's (`cache_profile`).
    pub(crate) cache_obs: crate::cache_profile::Tracker,
    /// Live external CLI loop-transport session and its per-agent MCP socket.
    pub(crate) external: tokio::sync::Mutex<Option<external::ExternalState>>,
    /// Persisted `{transport, external_id}` handle for resuming across restarts.
    persisted_external: Mutex<Option<pled_harness_store::ExternalSessionRef>>,
    /// Model/effort switch requested while an external turn was running; applied
    /// before the next `send` (or cleared when switching to an API provider).
    pending_external_route: Mutex<Option<external::PendingExternalRoute>>,
    /// Effort sent on the last request of the current wire prefix (cache-safe auto effort).
    last_sent_effort: Mutex<Option<Effort>>,
}

/// What the agent's activity reads while its model streams prose or reasoning (native
/// and CLI turns alike); a streamed tool call reads `preparing <tool>`, a running one
/// its title (`precheck`).
pub(crate) const STREAMING_TEXT: &str = "writing";
pub(crate) const STREAMING_REASONING: &str = "thinking";

impl Agent {
    pub fn new(
        id: AgentId,
        info: AgentInfo,
        history: History,
        tools: ToolRegistry,
        history_page: u32,
        prompt: Option<String>,
    ) -> Self {
        let mut transcript = TranscriptState::new(history_page as usize * 2);
        // A fork/brief is persisted before spawn but has no live transcript cells.
        if history.next_seq > 0 {
            transcript.seed_from_store(history.next_seq);
        }
        Self {
            id: RwLock::new(Arc::new(id)),
            info: RwLock::new(info),
            history: Mutex::new(history),
            pending_user_messages: Mutex::new(VecDeque::new()),
            discarded_message_seqs: Mutex::new(HashSet::new()),
            admission_turn: Mutex::new(None),
            cancelled_admissions: Mutex::new(CancelledAdmissions::default()),
            turn_fence: Mutex::new(TurnFenceState::default()),
            turn_usage: Mutex::new(Usage::default()),
            telemetry_route: Mutex::new(crate::telemetry::TurnRoute::default()),
            stream_usage: Mutex::new(Usage::default()),
            live_counted: Mutex::default(),
            injections: InjectionQueue::default(),
            mailbox: crate::rpc::Mailbox::default(),
            compaction_generation: std::sync::atomic::AtomicU64::new(0),
            observed_context: Mutex::new(None),
            tools: RwLock::new(tools),
            cancel: Mutex::new(None),
            stop_requested: std::sync::atomic::AtomicBool::new(false),
            user_interrupted: std::sync::atomic::AtomicBool::new(false),
            hook_lock: tokio::sync::Mutex::new(()),
            turn_generation: std::sync::atomic::AtomicU64::new(0),
            turn_lock: TurnLock::new(),
            message_write_lock: Arc::new(tokio::sync::Mutex::new(())),
            transcript: Mutex::new(transcript),
            prompt: RwLock::new(prompt),
            history_before_turn: Mutex::new(None),
            frozen_prompt: Mutex::new(None),
            profile_pin: Mutex::new(None),
            announced: Mutex::new(None),
            spawned_at: Mutex::new(None),
            fusion: Mutex::new(None),
            plan_reminders: Mutex::new(crate::plan_reminder::Budget::default()),
            steps: std::sync::atomic::AtomicU32::new(0),
            step_capped: std::sync::atomic::AtomicBool::new(false),
            spin_stopped: std::sync::atomic::AtomicBool::new(false),
            idle: crate::idle_cache::IdleCache::default(),
            economy: crate::economy::AgentEconomy::default(),
            cache_obs: crate::cache_profile::Tracker::default(),
            external: tokio::sync::Mutex::new(None),
            persisted_external: Mutex::new(None),
            pending_external_route: Mutex::new(None),
            last_sent_effort: Mutex::new(None),
        }
    }
    /// Mark this agent as freshly spawned, which starts the clock the turn loop
    /// reads to report time-to-first-token. Only the spawn path calls it: a
    /// resumed subagent has no spawn to measure, and measuring from its reopen
    /// would report resume cost as launch cost.
    pub(crate) fn mark_spawned_at(&self, at: std::time::Instant) {
        *self.spawned_at.lock().unwrap_or_else(|p| p.into_inner()) = Some(at);
    }

    /// How long ago this agent was spawned, if it was.
    pub(crate) fn since_spawn(&self) -> Option<std::time::Duration> {
        self.spawned_at
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .map(|at| at.elapsed())
    }

    pub fn new_with_transcript(
        id: AgentId,
        info: AgentInfo,
        history: History,
        tools: ToolRegistry,
        transcript: TranscriptState,
        prompt: Option<String>,
    ) -> Self {
        Self {
            id: RwLock::new(Arc::new(id)),
            info: RwLock::new(info),
            history: Mutex::new(history),
            pending_user_messages: Mutex::new(VecDeque::new()),
            discarded_message_seqs: Mutex::new(HashSet::new()),
            admission_turn: Mutex::new(None),
            cancelled_admissions: Mutex::new(CancelledAdmissions::default()),
            turn_fence: Mutex::new(TurnFenceState::default()),
            turn_usage: Mutex::new(Usage::default()),
            telemetry_route: Mutex::new(crate::telemetry::TurnRoute::default()),
            stream_usage: Mutex::new(Usage::default()),
            live_counted: Mutex::default(),
            injections: InjectionQueue::default(),
            mailbox: crate::rpc::Mailbox::default(),
            compaction_generation: std::sync::atomic::AtomicU64::new(0),
            observed_context: Mutex::new(None),
            tools: RwLock::new(tools),
            cancel: Mutex::new(None),
            stop_requested: std::sync::atomic::AtomicBool::new(false),
            user_interrupted: std::sync::atomic::AtomicBool::new(false),
            hook_lock: tokio::sync::Mutex::new(()),
            turn_generation: std::sync::atomic::AtomicU64::new(0),
            turn_lock: TurnLock::new(),
            message_write_lock: Arc::new(tokio::sync::Mutex::new(())),
            transcript: Mutex::new(transcript),
            prompt: RwLock::new(prompt),
            history_before_turn: Mutex::new(None),
            frozen_prompt: Mutex::new(None),
            profile_pin: Mutex::new(None),
            announced: Mutex::new(None),
            spawned_at: Mutex::new(None),
            fusion: Mutex::new(None),
            plan_reminders: Mutex::new(crate::plan_reminder::Budget::default()),
            steps: std::sync::atomic::AtomicU32::new(0),
            step_capped: std::sync::atomic::AtomicBool::new(false),
            spin_stopped: std::sync::atomic::AtomicBool::new(false),
            idle: crate::idle_cache::IdleCache::default(),
            economy: crate::economy::AgentEconomy::default(),
            cache_obs: crate::cache_profile::Tracker::default(),
            external: tokio::sync::Mutex::new(None),
            persisted_external: Mutex::new(None),
            pending_external_route: Mutex::new(None),
            last_sent_effort: Mutex::new(None),
        }
    }
    /// Generation of the current history.
    pub fn compaction_generation(&self) -> u64 {
        self.compaction_generation
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// This agent's history was compacted or cleared.
    pub fn note_compacted(&self) {
        self.compaction_generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    pub fn id(&self) -> AgentId {
        (*self.id_arc()).clone()
    }

    pub fn id_arc(&self) -> Arc<AgentId> {
        self.id
            .read()
            .map(|id| id.clone())
            .unwrap_or_else(|p| p.into_inner().clone())
    }

    pub fn set_id(&self, new_id: AgentId) {
        if let Ok(mut guard) = self.id.write() {
            *guard = Arc::new(new_id);
        } else if let Err(poisoned) = self.id.write() {
            *poisoned.into_inner() = Arc::new(new_id);
        }
    }

    pub fn with_id<R>(&self, f: impl FnOnce(&AgentId) -> R) -> R {
        let guard = self.id.read().unwrap_or_else(|p| p.into_inner());
        f(&guard)
    }

    pub fn prompt(&self) -> Option<String> {
        self.prompt
            .read()
            .map(|p| p.clone())
            .unwrap_or_else(|p| p.into_inner().clone())
    }

    pub fn set_prompt(&self, prompt: Option<String>) {
        if let Ok(mut guard) = self.prompt.write() {
            *guard = prompt;
        } else if let Err(p) = self.prompt.write() {
            *p.into_inner() = prompt;
        }
    }

    pub fn info(&self) -> AgentInfo {
        self.info
            .read()
            .map(|i| i.clone())
            .unwrap_or_else(|poisoned| poisoned.into_inner().clone())
    }

    pub fn status(&self) -> AgentStatus {
        self.info
            .read()
            .map(|i| i.status)
            .unwrap_or_else(|poisoned| poisoned.into_inner().status)
    }

    /// What the last (or running) fusion turn cost, per half. `None` when
    /// fusion is off for this agent — the common case, and the one a client
    /// must render exactly as it rendered before fusion existed.
    pub fn fusion_trace(&self) -> Option<crate::fusion::FusionTrace> {
        self.fusion
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
    /// Update status/activity; the caller emits `AgentUpdated` through the session.
    /// A live status clears the finish stamp (a `continue`d agent is running
    /// again); a terminal one stamps it once.
    pub fn set_status(&self, status: AgentStatus, activity: Option<String>) {
        if let Ok(mut info) = self.info.write() {
            info.status = status;
            info.activity = activity;
            if status.is_live() {
                info.finished_at_ms = None;
            } else if info.finished_at_ms.is_none() {
                info.finished_at_ms = Some(pled_harness_types::now_ms());
            }
        }
    }

    /// [`set_status`](Self::set_status) only if the agent is still in status
    /// `from`, checked and set under one write lock: a stop that landed meanwhile
    /// (`Stopped`) wins over a waiter putting its old status back. Returns whether
    /// it changed.
    pub fn restore_status(
        &self,
        from: AgentStatus,
        status: AgentStatus,
        activity: Option<String>,
    ) -> bool {
        let mut info = self.info.write().unwrap_or_else(|p| p.into_inner());
        if info.status != from {
            return false;
        }
        info.status = status;
        info.activity = activity;
        if status.is_live() {
            info.finished_at_ms = None;
        } else if info.finished_at_ms.is_none() {
            info.finished_at_ms = Some(pled_harness_types::now_ms());
        }
        true
    }

    /// Labels a working agent with what its model is streaming (`thinking`,
    /// `writing`, `preparing edit`): `Thinking` with `activity`, under one write
    /// lock. Only a `Thinking`/`RunningTool` agent is relabelled, so an approval
    /// or `ask_parent` wait, a stop or a finished turn keep their status. Returns
    /// whether anything changed: per-delta callers emit `AgentUpdated` only then.
    pub fn set_stream_activity(&self, activity: &str) -> bool {
        let unchanged = |info: &AgentInfo| {
            !matches!(
                info.status,
                AgentStatus::Thinking | AgentStatus::RunningTool
            ) || (info.status == AgentStatus::Thinking
                && info.activity.as_deref() == Some(activity))
        };
        // Read first: almost every delta finds the label already set.
        if unchanged(&self.info.read().unwrap_or_else(|p| p.into_inner())) {
            return false;
        }
        let mut info = self.info.write().unwrap_or_else(|p| p.into_inner());
        if unchanged(&info) {
            return false;
        }
        info.status = AgentStatus::Thinking;
        info.activity = Some(activity.to_owned());
        true
    }

    /// Terminal `Failed` status: records the error text and stamps the finish
    /// time in one write. Poison-tolerant — this runs on panic-recovery paths
    /// where the lock may already be poisoned. The caller emits `AgentUpdated`.
    pub fn set_failed(&self, activity: Option<String>, error: String) {
        let mut info = self.info.write().unwrap_or_else(|p| p.into_inner());
        info.status = AgentStatus::Failed;
        info.activity = activity;
        info.error = Some(error);
        if info.finished_at_ms.is_none() {
            info.finished_at_ms = Some(pled_harness_types::now_ms());
        }
    }

    pub(crate) fn clear_error(&self) {
        self.info.write().unwrap_or_else(|p| p.into_inner()).error = None;
    }

    pub(crate) fn last_sent_effort(&self) -> Option<Effort> {
        *self
            .last_sent_effort
            .lock()
            .unwrap_or_else(|p| p.into_inner())
    }

    pub(crate) fn set_last_sent_effort(&self, effort: Effort) {
        *self
            .last_sent_effort
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(effort);
    }

    pub(crate) fn clear_effort_tracking(&self) {
        *self
            .last_sent_effort
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
    }
}

#[cfg(test)]
#[path = "agent_tests.rs"]
mod agent_tests;
