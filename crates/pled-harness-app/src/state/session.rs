//! Session-owned state, lifecycle resets, and deferred-work contexts.

mod event_buffer;
mod panel;
mod prompts;
mod turns;

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, atomic::AtomicU64};
use std::time::Instant;

use pled_harness_types::{Attach, Request, SessionId, SessionMeta, TurnId};

use event_buffer::BufferedEventKey;
pub(crate) use event_buffer::BufferedSessionEvent;
pub use panel::{PanelDiff, PanelState, PanelTarget};
pub use prompts::PromptBatch;

use super::{FilesState, GitState, InputState, PendingCopy, RailState};
use crate::state::activity::Phase;
use crate::state::questions::PendingQuestions;
use crate::state::transcript::{Transcript, TranscriptRender};

/// Frontend-neutral modifier flags for a multi-key chord prefix (e.g. `ctrl+x`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ChordModifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

/// Frontend-neutral key code for a multi-key chord prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChordCode {
    Char(char),
}

/// Frontend-neutral chord prefix key stored on [`SessionState::pending_chord`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChordKey {
    pub code: ChordCode,
    pub modifiers: ChordModifiers,
}

impl ChordKey {
    pub const fn new(code: ChordCode, modifiers: ChordModifiers) -> Self {
        Self { code, modifiers }
    }

    pub const fn ctrl_char(ch: char) -> Self {
        Self {
            code: ChordCode::Char(ch),
            modifiers: ChordModifiers {
                ctrl: true,
                alt: false,
                shift: false,
            },
        }
    }

    pub fn is_ctrl_char(self, ch: char) -> bool {
        self.modifiers.ctrl && self.code == ChordCode::Char(ch)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TurnEndMatch {
    Current,
    Duplicate,
    Stale,
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod session_tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionContext {
    pub generation: u64,
    pub deferred_epoch: u64,
    pub slot: usize,
    pub session: Option<SessionId>,
}

impl SessionContext {
    pub fn matches(
        &self,
        generation: u64,
        deferred_epoch: u64,
        slot: usize,
        session: Option<&SessionId>,
    ) -> bool {
        self.generation == generation
            && self.deferred_epoch == deferred_epoch
            && self.slot == slot
            && self.session.as_ref() == session
    }

    /// Whether the context still describes the generation that issued it. The
    /// deferred epoch is deliberately not part of this: a reconnect bumps it to
    /// strand the work in flight, and the retries that work leaves behind
    /// belong to the same session generation.
    pub fn issued_by(&self, generation: u64) -> bool {
        self.generation == generation
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiContext {
    pub generation: u64,
    pub deferred_epoch: u64,
    pub slot: usize,
}

#[derive(Clone, Debug)]
pub struct PendingAttach {
    pub context: SessionContext,
    pub attach: Attach,
    pub token: u64,
    pub client_session_epoch: Arc<AtomicU64>,
    pub retry_requested: bool,
    pub retry_count: u8,
}

impl PendingAttach {
    pub fn client_session_epoch(&self) -> u64 {
        self.client_session_epoch
            .load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn set_client_session_epoch(&self, epoch: u64) {
        self.client_session_epoch
            .store(epoch, std::sync::atomic::Ordering::Release);
    }

    pub fn epoch_signal(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.client_session_epoch)
    }
}

#[derive(Clone, Debug)]
pub struct UserMessageInFlight {
    pub id: u64,
    pub context: SessionContext,
    pub request: Request,
    pub sequence: PromptBatch,
    turn_generation: u64,
}

pub struct SessionState<T: TranscriptRender = (), D = ()> {
    pub generation: u64,
    pub deferred_epoch: u64,
    pub meta: Option<SessionMeta>,
    pub turn_active: bool,
    active_turn: Option<TurnId>,
    terminal_turn: Option<TurnId>,
    terminal_turn_unknown: bool,
    turn_generation: u64,
    pub user_msgs_in_flight: usize,
    pub turn_boundary_pending: bool,
    turn_cycle_observed: bool,
    /// Requests the prompt path waits behind (`state::barriers`).
    pub clear_in_flight: bool,
    pub settings_in_flight: usize,
    pub clear_outcome_unknown: bool,
    pub transcript: Transcript<T>,
    pub panel: PanelState<T, D>,
    pub files: FilesState,
    pub git: GitState<D>,
    pub rail: RailState,
    pub input: InputState,
    pub questions: PendingQuestions,
    pub running_bash: Option<tokio::sync::oneshot::Sender<()>>,
    running_bash_id: Option<u64>,
    next_bash_run_id: u64,
    pub pending_chord: Option<ChordKey>,
    pub turn_started_at: Option<Instant>,
    last_turn_started: Option<(Option<TurnId>, Instant)>,
    pub anim_frame: u64,
    /// The last `/analyze` reading. Held on the state rather than inside the
    /// overlay so a scroll does not re-ask the daemon, and so a client that
    /// reconnects while the page is open keeps what it was reading.
    pub analyze_report: Option<pled_harness_types::analyze::AnalyzeReport>,
    /// The last context-window breakdown (`Request::ContextBreakdown`), for the
    /// GUI's context view. Empty until that view asks.
    pub context_breakdown: Option<pled_harness_types::ContextBreakdown>,
    pub phase: Option<(Phase, Instant)>,
    /// The main agent's request is waiting on the provider (retry, queue).
    pub provider_wait: Option<super::wait::PendingWait>,
    pub phase_elapsed_ms: u64,
    /// Age of the main turn (`turn_started_at`) at the last `tick_phase`: the
    /// thinking line reads the whole turn, like Claude Code.
    pub turn_elapsed_ms: u64,
    pub started_at: Instant,
    pub second_parity: bool,
    pub last_focus_key: u8,
    pub overlay_since: Option<Instant>,
    pub pending_copy: Option<PendingCopy>,
    pub pending_requests: VecDeque<Request>,
    pub last_event_seq: Option<u64>,
    pub resync_want: bool,
    pub resync_from_prompt: bool,
    pub resync_in_flight: bool,
    pub resync_sent_at: Option<Instant>,
    pub in_flight_user_messages: VecDeque<UserMessageInFlight>,
    pub pending_sequences: VecDeque<PromptBatch>,
    pub retry_requests: VecDeque<PromptBatch>,
    buffered_events: VecDeque<BufferedSessionEvent>,
    buffered_event_keys: HashSet<BufferedEventKey>,
    buffered_event_bytes: usize,
    buffered_events_overflowed: bool,
    next_user_message_id: u64,
    next_attach_token: u64,
}

impl<T: TranscriptRender, D> SessionState<T, D> {
    pub fn new(transcript_cells: usize) -> Self {
        Self {
            generation: 0,
            deferred_epoch: 0,
            meta: None,
            turn_active: false,
            active_turn: None,
            terminal_turn: None,
            terminal_turn_unknown: false,
            turn_generation: 0,
            user_msgs_in_flight: 0,

            turn_boundary_pending: false,
            turn_cycle_observed: false,
            clear_in_flight: false,
            settings_in_flight: 0,
            clear_outcome_unknown: false,
            transcript: Transcript::new(transcript_cells),
            panel: PanelState::new(transcript_cells),
            files: FilesState::default(),
            git: GitState::default(),
            rail: RailState::default(),
            input: InputState::default(),
            questions: PendingQuestions::default(),
            running_bash: None,
            running_bash_id: None,
            next_bash_run_id: 0,
            pending_chord: None,
            turn_started_at: None,
            last_turn_started: None,
            anim_frame: 0,
            analyze_report: None,
            context_breakdown: None,
            phase: None,
            provider_wait: None,
            phase_elapsed_ms: 0,
            turn_elapsed_ms: 0,
            started_at: Instant::now(),
            second_parity: false,
            last_focus_key: 0,
            overlay_since: None,
            pending_copy: None,
            pending_requests: VecDeque::new(),
            last_event_seq: None,
            resync_want: false,
            resync_from_prompt: false,
            resync_in_flight: false,
            resync_sent_at: None,
            in_flight_user_messages: VecDeque::new(),
            pending_sequences: VecDeque::new(),
            retry_requests: VecDeque::new(),
            buffered_events: VecDeque::new(),
            buffered_event_keys: HashSet::new(),
            buffered_event_bytes: 0,
            buffered_events_overflowed: false,

            next_user_message_id: 0,

            next_attach_token: 0,
        }
    }

    pub fn reset(&mut self, transcript_cells: usize) {
        let generation = self.generation.wrapping_add(1);
        let generation = if generation == 0 { 1 } else { generation };
        let deferred_epoch = self.deferred_epoch;
        let turn_generation = self.turn_generation;
        let next_user_message_id = self.next_user_message_id;
        let next_attach_token = self.next_attach_token;
        let next_bash_run_id = self.next_bash_run_id;
        // The composer is the user's, not the session's: the draft, prompt and
        // `!` histories follow them to the next session. What is tied to the
        // session leaves: the queue (`leave_active_slot` stashes it per
        // session), history browsing, and the cwd-keyed completion caches.
        let mut input = std::mem::take(&mut self.input);
        input.prompt_queue.clear();
        input.leave_history();
        input.at_comp = Default::default();
        input.bash_comp = Default::default();
        *self = Self::new(transcript_cells);
        self.input = input;
        self.generation = generation;
        self.deferred_epoch = deferred_epoch;
        self.turn_generation = turn_generation;
        self.next_user_message_id = next_user_message_id;
        self.next_attach_token = next_attach_token;
        self.next_bash_run_id = next_bash_run_id;
    }

    pub fn start_bash_run(&mut self, cancel: tokio::sync::oneshot::Sender<()>) -> u64 {
        self.next_bash_run_id = self.next_bash_run_id.wrapping_add(1);
        let id = self.next_bash_run_id;
        self.running_bash = Some(cancel);
        self.running_bash_id = Some(id);
        id
    }

    pub fn finish_bash_run(&mut self, id: u64) -> bool {
        if self.running_bash_id != Some(id) {
            return false;
        }
        self.running_bash = None;
        self.running_bash_id = None;
        true
    }

    pub fn invalidate_bash_run(&mut self) {
        self.running_bash = None;
        self.running_bash_id = None;
    }

    /// Replies scoped to the old epoch no longer fold, so the request
    /// barriers waiting on them go with it.
    pub fn advance_deferred_epoch(&mut self) {
        self.drop_request_barriers();
        loop {
            self.deferred_epoch = self.deferred_epoch.wrapping_add(1);
            if self.deferred_epoch != 0 {
                return;
            }
        }
    }

    pub fn cancel_deferred_work(&mut self) {
        self.invalidate_bash_run();
        self.transcript.loading_history = false;
        self.rail.cancel_agent_page();
        self.input.at_comp.in_flight = None;
        self.input.bash_comp.in_flight = None;
        self.files.preview_in_flight = None;
        self.files.statused_at = None;
        self.files.statuses_in_flight = false;
        self.files.diff_in_flight = None;
        self.rail.task_tail_in_flight = None;
        self.git.loading = false;
        self.git.loading_more = false;
        self.git.log_after = None;
        self.git.show_in_flight = None;
        self.resync_in_flight = false;
        self.resync_from_prompt = false;
    }

    pub fn allocate_attach_token(&mut self) -> u64 {
        loop {
            self.next_attach_token = self.next_attach_token.wrapping_add(1);
            if self.next_attach_token != 0 {
                return self.next_attach_token;
            }
        }
    }
}

impl<T: TranscriptRender, D> Default for SessionState<T, D> {
    fn default() -> Self {
        Self::new(300)
    }
}
