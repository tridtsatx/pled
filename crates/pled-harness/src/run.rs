//! `pled run`: headless prompt execution.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use pled_harness_client::{
    Client, ClientError, ClientEvent, ClientEventContext, ClientOptions, EventReceiver,
};
use pled_harness_config::Paths;
use pled_harness_i18n::{key, t};
use pled_harness_types::ids::{ClientId, PermissionId};
use pled_harness_types::{
    AgentId, AgentInfo, AgentStatus, Attach, CallId, Event, FileAttachment, PermissionDecision,
    PermissionRequest, Reply, Request, SessionId, SessionSnapshot, ToastLevel, ToolStatus,
    TranscriptItem, TranscriptKind, TurnId, TurnStop,
};

#[path = "run/driver.rs"]
mod driver;
#[path = "run/output.rs"]
mod output;
#[path = "run/requests.rs"]
mod requests;
#[path = "run/schema.rs"]
mod schema;
#[path = "run/turn.rs"]
mod turn;

#[cfg(test)]
use driver::run_headless;
use driver::run_headless_with_extras;
use output::{
    finish_turn, json_event_line, print_stdout_line, print_text, snapshot_json_line,
    tool_status_key,
};
use requests::{
    apply_snapshot, drain_pending_permissions, fetch_recovery_snapshot, submit_prompt,
    wait_for_attached_snapshot,
};
pub(crate) use schema::load_output_schema;

#[cfg(test)]
#[path = "run_tests.rs"]
mod run_tests;

const MAX_RETAINED_TRANSCRIPT_ITEMS: usize = 256;
const MAX_RETAINED_TOOL_STATUSES: usize = 256;
const MAX_RETAINED_PERMISSION_IDS: usize = 256;
const HEADLESS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30 * 60);
const INTERRUPT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

pub struct RunOptions {
    pub prompt: String,
    pub json: bool,
    pub attach: Attach,
    /// Session-bound requests sent right after attaching (`SetModel` and the
    /// like for a resumed session; see `cli::override_requests`).
    pub overrides: Vec<Request>,
    pub socket: Option<PathBuf>,
    pub paths: Paths,
}

#[derive(Default)]
pub struct RunExtras {
    pub files: Vec<FileAttachment>,
    pub timeout: Option<std::time::Duration>,
    pub output_schema: Option<serde_json::Value>,
}

#[allow(dead_code)]
pub fn run(opts: RunOptions) -> anyhow::Result<()> {
    run_with_extras(opts, RunExtras::default())
}

pub fn run_with_extras(opts: RunOptions, extras: RunExtras) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| anyhow::anyhow!("failed to create tokio runtime: {err}"))?;

    rt.block_on(run_headless_with_extras(opts, extras))
}

#[derive(Default)]
struct HeadlessItem {
    text: String,
    complete: bool,
}

#[derive(Default)]
struct SubagentFence {
    turn: Option<TurnId>,
}

struct PendingPermission {
    request: PermissionRequest,
    reply_sent: bool,
}

struct RunState {
    session_id: SessionId,
    context: ClientEventContext,
    item_floor: Option<u64>,
    event_floor: u64,
    snapshot_floor: u64,
    snapshot_ready: bool,
    global_event_floor: Option<u64>,
    items: HashMap<u64, HeadlessItem>,
    tool_statuses: HashMap<CallId, ToolStatus>,
    tool_status_order: VecDeque<CallId>,
    seen_permissions: HashSet<PermissionId>,
    seen_permission_order: VecDeque<PermissionId>,
    pending_permissions: HashMap<PermissionId, PendingPermission>,
    admission_turn: TurnId,
    active_turn: Option<TurnId>,
    terminal_turn: Option<TurnId>,
    terminal_stop: Option<TurnStop>,
    main_turn_active: bool,
    subagent_blocked_terminal: bool,
    redrive_pending: bool,
    redrive_expected: bool,
    subagents: HashMap<AgentId, SubagentFence>,
    prompt_submitted: bool,
}

impl RunState {
    fn new(
        snapshot: &SessionSnapshot,
        context: ClientEventContext,
        admission_turn: TurnId,
    ) -> Self {
        let item_floor = snapshot
            .transcript
            .iter()
            .filter(|item| {
                !matches!(
                    &item.kind,
                    TranscriptKind::Assistant {
                        complete: false,
                        ..
                    } | TranscriptKind::Reasoning {
                        complete: false,
                        ..
                    }
                )
            })
            .map(|item| item.seq)
            .max();
        let items: HashMap<u64, HeadlessItem> = snapshot
            .transcript
            .iter()
            .filter_map(|item| {
                if !item.agent.is_main() {
                    return None;
                }
                match &item.kind {
                    TranscriptKind::Assistant {
                        text,
                        complete: false,
                        ..
                    } => Some((
                        item.seq,
                        HeadlessItem {
                            text: text.clone(),
                            complete: false,
                        },
                    )),
                    _ => None,
                }
            })
            .collect();
        let mut state = Self {
            session_id: snapshot.meta.id.clone(),
            context,
            item_floor,
            event_floor: snapshot.seq,
            snapshot_floor: snapshot.seq,
            snapshot_ready: true,
            global_event_floor: None,
            items,
            tool_statuses: HashMap::new(),
            tool_status_order: VecDeque::new(),
            seen_permissions: HashSet::new(),
            seen_permission_order: VecDeque::new(),
            pending_permissions: HashMap::new(),
            admission_turn,
            active_turn: snapshot.active_turn.clone(),
            terminal_turn: None,
            terminal_stop: None,
            main_turn_active: snapshot.turn_active,
            subagent_blocked_terminal: false,
            redrive_pending: false,
            redrive_expected: false,
            subagents: HashMap::new(),
            prompt_submitted: false,
        };
        state.prune_items();
        for request in &snapshot.pending_permissions {
            state.observe_permission(request);
        }
        state.observe_snapshot_agents(&snapshot.agents);
        state
    }

    fn accepts_context(&self, context: &ClientEventContext) -> bool {
        context == &self.context && context.session.as_ref() == Some(&self.session_id)
    }

    fn observe_connected(&mut self, context: &ClientEventContext, client: &Client) -> bool {
        if self.context.session.as_ref() != Some(&self.session_id)
            || context.session.as_ref() != Some(&self.session_id)
            || context != &client.event_context()
            || context.connection_epoch < self.context.connection_epoch
            || context.session_epoch < self.context.session_epoch
        {
            return false;
        }
        let reconnected = context.connection_epoch > self.context.connection_epoch;
        self.context = context.clone();
        self.event_floor = self.event_floor.max(client.session_event_floor());
        if reconnected {
            self.snapshot_ready = false;
            self.event_floor = 0;
            self.snapshot_floor = 0;
            self.global_event_floor = None;
            self.reset_lifecycle_after_disconnect();
        }
        true
    }

    fn mark_disconnected(&mut self, context: &ClientEventContext) -> bool {
        if context.session.as_ref() != Some(&self.session_id)
            || context.connection_epoch < self.context.connection_epoch
            || context.session_epoch < self.context.session_epoch
        {
            return false;
        }
        self.snapshot_ready = false;
        self.reset_lifecycle_after_disconnect();
        true
    }

    fn mark_resync(&mut self, context: &ClientEventContext) -> bool {
        if !self.accepts_context(context) {
            return false;
        }
        self.snapshot_ready = false;
        true
    }

    fn reset_lifecycle_after_disconnect(&mut self) {
        for pending in self.pending_permissions.values_mut() {
            pending.reply_sent = false;
        }
        for subagent in self.subagents.values_mut() {
            subagent.turn = None;
        }
    }

    fn accept_event_for(
        &mut self,
        context: &ClientEventContext,
        current_context: &ClientEventContext,
        seq: u64,
        event: &Event,
    ) -> bool {
        if !self.accepts_context(context) || context != current_context {
            return false;
        }
        if event.is_global() {
            if self.global_event_floor.is_some_and(|floor| seq <= floor) {
                return false;
            }
            self.global_event_floor = Some(seq);
            return true;
        }
        if !self.snapshot_ready || seq <= self.event_floor {
            return false;
        }
        self.event_floor = seq;
        true
    }

    fn accept_event(
        &mut self,
        context: &ClientEventContext,
        seq: u64,
        event: &Event,
        client: &Client,
    ) -> bool {
        self.accept_event_for(context, &client.event_context(), seq, event)
    }

    fn accept_snapshot(
        &mut self,
        context: &ClientEventContext,
        snapshot: &SessionSnapshot,
        client: &Client,
    ) -> bool {
        if !self.accepts_context(context)
            || context != &client.event_context()
            || snapshot.meta.id != self.session_id
            || snapshot.seq < self.snapshot_floor
            || (snapshot.seq == self.snapshot_floor && self.snapshot_ready)
        {
            return false;
        }
        self.snapshot_floor = snapshot.seq;
        self.event_floor = self.event_floor.max(snapshot.seq);
        self.snapshot_ready = true;
        true
    }

    fn prune_seen_permissions(&mut self) {
        while self.seen_permission_order.len() > MAX_RETAINED_PERMISSION_IDS {
            if let Some(evicted) = self.seen_permission_order.pop_front() {
                self.seen_permissions.remove(&evicted);
            }
        }
    }

    fn observe_permission(&mut self, request: &PermissionRequest) -> bool {
        if !self.seen_permissions.insert(request.id.clone()) {
            return false;
        }
        self.seen_permission_order.push_back(request.id.clone());
        self.pending_permissions.insert(
            request.id.clone(),
            PendingPermission {
                request: request.clone(),
                reply_sent: false,
            },
        );
        self.prune_seen_permissions();
        true
    }

    fn next_permission(&self) -> Option<(PermissionId, PermissionRequest)> {
        self.pending_permissions.iter().find_map(|(id, pending)| {
            (!pending.reply_sent).then(|| (id.clone(), pending.request.clone()))
        })
    }

    fn mark_permission_replied(&mut self, id: &PermissionId) {
        if let Some(pending) = self.pending_permissions.get_mut(id) {
            pending.reply_sent = true;
        }
    }

    fn reconcile_permissions(&mut self, snapshot: &SessionSnapshot) {
        let pending = snapshot
            .pending_permissions
            .iter()
            .map(|request| request.id.clone())
            .collect::<HashSet<_>>();
        for request in &snapshot.pending_permissions {
            self.observe_permission(request);
        }
        self.pending_permissions
            .retain(|id, _| pending.contains(id));
        for pending in self.pending_permissions.values_mut() {
            pending.reply_sent = false;
        }
    }

    fn finish_permission(&mut self, id: &PermissionId) {
        self.pending_permissions.remove(id);
        self.prune_seen_permissions();
    }
}

enum PromptAttempt {
    Submitted,
    Retry,
}

enum SnapshotOutcome {
    Ignored,
    Continue,
    Complete(TurnStop),
}

struct SnapshotInput<'a> {
    context: &'a ClientEventContext,
    snapshot: &'a SessionSnapshot,
    json: bool,
    recovery_reason: Option<&'a str>,
    prompt: &'a str,
    files: &'a [FileAttachment],
    message_id: &'a str,
}
