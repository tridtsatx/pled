//! Correlate prompt admission, event sequence numbers and terminal snapshots.

use super::*;

enum MainTurnAdmission {
    Idle,
    AwaitingNewTurn,
    Active(TurnId),
}

pub(super) struct PromptEventState {
    session: HarnessSessionId,
    expected: ClientEventContext,
    session_seq: u64,
    pub(super) session_snapshot_ready: bool,
    pub(super) snapshot_applied: bool,
    admission: MainTurnAdmission,
    prompt_submitted: bool,
    pub(super) turn_started_confirmed: bool,
    expected_turn: Option<TurnId>,
    admission_request: Option<Request>,
    fence_attempts: u8,
    prompt_floor_seq: u64,
    prompt_transcript_floor: u64,
}

impl PromptEventState {
    pub(super) fn new_correlated(
        session: HarnessSessionId,
        context: ClientEventContext,
        session_seq: u64,
        turn_active: bool,
        expected_turn: TurnId,
        admission_request: Option<Request>,
    ) -> Self {
        Self {
            session,
            expected: context,
            session_seq,
            session_snapshot_ready: true,
            snapshot_applied: false,
            admission: if turn_active {
                MainTurnAdmission::AwaitingNewTurn
            } else {
                MainTurnAdmission::Idle
            },
            prompt_submitted: false,
            turn_started_confirmed: false,
            expected_turn: Some(expected_turn),
            admission_request,
            fence_attempts: 0,
            prompt_floor_seq: session_seq,
            prompt_transcript_floor: 0,
        }
    }

    #[cfg(test)]
    pub(super) fn new(
        session: HarnessSessionId,
        context: ClientEventContext,
        session_seq: u64,
        turn_active: bool,
    ) -> Self {
        Self {
            session,
            expected: context,
            session_seq,
            session_snapshot_ready: true,
            snapshot_applied: false,
            admission: if turn_active {
                MainTurnAdmission::AwaitingNewTurn
            } else {
                MainTurnAdmission::Idle
            },
            prompt_submitted: false,
            turn_started_confirmed: false,
            expected_turn: None,
            admission_request: None,
            fence_attempts: 0,
            prompt_floor_seq: session_seq,
            prompt_transcript_floor: 0,
        }
    }

    #[cfg(test)]
    pub(super) fn observe(&mut self, client_event: &ClientEvent) -> bool {
        match client_event {
            ClientEvent::Connected { context, .. } => self.accept_connected(context),
            ClientEvent::Snapshot { context, snapshot } => self.accept_snapshot(context, snapshot),
            ClientEvent::ResyncNeeded { context } => self.accept_resync(context),
            ClientEvent::Event {
                context,
                seq,
                event,
            } => self.accept_event(context, *seq, event),
            ClientEvent::Disconnected { .. } | ClientEvent::Reconnecting { .. } => {
                self.session_snapshot_ready = false;
                false
            }
            ClientEvent::AttachFailed {
                context,
                attach,
                reason,
            } => {
                if self.accept_attach_failed(context, attach) {
                    log::error!("session attach failed: {attach:?}: {reason}");
                }
                false
            }
        }
    }

    pub(super) fn accept_connected(&mut self, context: &ClientEventContext) -> bool {
        let reconnected = context.connection_epoch > self.expected.connection_epoch;
        if !self.accept_context(context) {
            return false;
        }
        if reconnected {
            self.session_snapshot_ready = false;
            self.snapshot_applied = false;
        }
        true
    }

    fn accept_context(&mut self, context: &ClientEventContext) -> bool {
        if context.session.as_ref() != Some(&self.session)
            || context.session_epoch != self.expected.session_epoch
            || context.connection_epoch < self.expected.connection_epoch
        {
            return false;
        }
        self.expected = context.clone();
        true
    }

    pub(super) fn current_context(&self) -> ClientEventContext {
        self.expected.clone()
    }

    pub(super) fn accept_attach_failed(
        &mut self,
        context: &ClientEventContext,
        attach: &Attach,
    ) -> bool {
        if !matches!(&attach, Attach::Resume { session, .. } if session == &self.session)
            || context
                .session
                .as_ref()
                .is_some_and(|session| session != &self.session)
            || context.connection_epoch < self.expected.connection_epoch
            || (context.connection_epoch == self.expected.connection_epoch
                && context.session_epoch < self.expected.session_epoch)
        {
            return false;
        }
        self.expected.connection_epoch = context.connection_epoch;
        if context.session_epoch != 0 {
            self.expected.session_epoch = context.session_epoch;
        }
        self.session_snapshot_ready = false;
        self.snapshot_applied = false;
        true
    }

    pub(super) fn accept_snapshot(
        &mut self,
        context: &ClientEventContext,
        snapshot: &SessionSnapshot,
    ) -> bool {
        if snapshot.meta.id != self.session
            || (context == &self.expected
                && self.session_snapshot_ready
                && self.snapshot_applied
                && snapshot.seq < self.session_seq)
            || !self.accept_context(context)
        {
            return false;
        }
        self.session_seq = snapshot.seq;
        self.session_snapshot_ready = true;
        self.snapshot_applied = true;
        if snapshot.turn_active {
            if let Some(expected) = self.expected_turn.as_ref()
                && snapshot.active_turn.as_ref() == Some(expected)
            {
                self.admission = MainTurnAdmission::Active(expected.clone());
                self.turn_started_confirmed = true;
            } else if !matches!(self.admission, MainTurnAdmission::Active(_)) {
                self.admission = MainTurnAdmission::AwaitingNewTurn;
            }
        } else if let Some(expected) = self.expected_turn.as_ref()
            && snapshot.terminal_turn.as_ref() == Some(expected)
        {
            self.admission = MainTurnAdmission::Idle;
            self.turn_started_confirmed = true;
        } else if !self.awaiting_new_turn() {
            self.admission = MainTurnAdmission::Idle;
        }
        true
    }

    pub(super) fn set_prompt_floor(&mut self, seq: u64, transcript_floor: u64) {
        self.prompt_floor_seq = seq;
        self.prompt_transcript_floor = transcript_floor;
    }

    pub(super) fn record_snapshot_boundary(&mut self, turn_active: bool) {
        if self.awaiting_new_turn() && !turn_active {
            return;
        }
        self.admission = if turn_active {
            MainTurnAdmission::AwaitingNewTurn
        } else {
            MainTurnAdmission::Idle
        };
    }

    pub(super) fn accept_resync(&mut self, context: &ClientEventContext) -> bool {
        if !self.accept_context(context) {
            return false;
        }
        self.session_snapshot_ready = false;
        self.snapshot_applied = false;
        true
    }

    fn accept_global_context(&mut self, context: &ClientEventContext) -> bool {
        if context
            .session
            .as_ref()
            .is_some_and(|session| session != &self.session)
        {
            return false;
        }
        if context.connection_epoch == 0 {
            return true;
        }
        if context.connection_epoch < self.expected.connection_epoch {
            return false;
        }
        if context.connection_epoch > self.expected.connection_epoch {
            self.expected.connection_epoch = context.connection_epoch;
            self.session_snapshot_ready = false;
            self.snapshot_applied = false;
        }
        true
    }

    pub(super) fn accept_event(
        &mut self,
        context: &ClientEventContext,
        seq: u64,
        event: &Event,
    ) -> bool {
        if event.is_global() {
            return self.accept_global_context(context);
        }
        if context != &self.expected {
            return false;
        }
        if !self.session_snapshot_ready || seq <= self.session_seq {
            return false;
        }
        self.session_seq = seq;
        if let Event::TurnStarted { agent, turn } = event
            && agent.is_main()
            && self
                .expected_turn
                .as_ref()
                .is_none_or(|expected| expected == turn)
        {
            self.admission = MainTurnAdmission::Active(turn.clone());
            self.turn_started_confirmed = true;
        }
        true
    }

    pub(super) fn ends_active_turn(&self, agent: &AgentId, turn: &TurnId) -> bool {
        agent.is_main()
            && matches!(&self.admission, MainTurnAdmission::Active(active) if active == turn)
    }

    pub(super) fn complete_turn(&mut self, agent: &AgentId, turn: &TurnId) -> bool {
        if !self.ends_active_turn(agent, turn) {
            return false;
        }
        self.admission = MainTurnAdmission::Idle;
        true
    }

    pub(super) fn prepare_prompt_submission(&mut self, turn_active: bool) {
        self.record_snapshot_boundary(turn_active);
    }

    pub(super) fn mark_prompt_submitted(&mut self) {
        self.prompt_submitted = true;
    }

    pub(super) fn awaiting_new_turn(&self) -> bool {
        matches!(self.admission, MainTurnAdmission::AwaitingNewTurn)
    }

    pub(super) fn needs_admission_fence(&self) -> bool {
        self.prompt_submitted && !self.turn_started_confirmed
    }

    pub(super) fn take_admission_fence(&mut self) -> Option<Request> {
        if !self.needs_admission_fence()
            || self.fence_attempts >= SESSION_REQUEST_MAX_ATTEMPTS as u8
        {
            return None;
        }
        self.fence_attempts += 1;
        self.admission_request.clone()
    }

    pub(super) fn idle_snapshot_stop(&self, snapshot: &SessionSnapshot) -> Option<AcpStopReason> {
        if !self.prompt_submitted || !self.turn_started_confirmed || snapshot.turn_active {
            return None;
        }
        if let Some(expected) = self.expected_turn.as_ref()
            && snapshot
                .terminal_turn
                .as_ref()
                .is_some_and(|terminal| terminal != expected)
        {
            return None;
        }
        let main = snapshot.agents.iter().find(|agent| agent.id.is_main());
        let main_status = main.map(|agent| agent.status);
        if self.expected_turn.is_none()
            && main
                .is_some_and(|agent| agent.status == AgentStatus::Failed || agent.error.is_some())
        {
            return None;
        }
        if snapshot.terminal_error.is_some() {
            return None;
        }
        if self.awaiting_new_turn() && main_status != Some(AgentStatus::Stopped) {
            return None;
        }
        Some(if main_status == Some(AgentStatus::Stopped) {
            AcpStopReason::Cancelled
        } else {
            AcpStopReason::EndTurn
        })
    }

    pub(super) fn snapshot_terminal_error(&self, snapshot: &SessionSnapshot) -> Option<AcpError> {
        if !self.prompt_submitted
            || !self.turn_started_confirmed
            || snapshot.turn_active
            || snapshot.seq <= self.prompt_floor_seq
        {
            return None;
        }
        if let Some(expected) = self.expected_turn.as_ref() {
            if snapshot
                .terminal_turn
                .as_ref()
                .is_some_and(|terminal| terminal != expected)
            {
                return None;
            }
        } else if snapshot.terminal_turn.is_none()
            && snapshot.terminal_error.is_none()
            && let Some(agent) = snapshot.agents.iter().find(|agent| agent.id.is_main())
            && (agent.status == AgentStatus::Failed || agent.error.is_some())
        {
            return Some(AcpError::Client(ClientError::Daemon(
                agent
                    .error
                    .clone()
                    .unwrap_or_else(|| "main turn failed".to_string()),
            )));
        }
        if let Some(error) = snapshot.terminal_error.clone() {
            return Some(AcpError::Client(ClientError::Daemon(error)));
        }
        snapshot.transcript.iter().find_map(|item| {
            if !item.agent.is_main() || item.seq <= self.prompt_transcript_floor {
                return None;
            }
            let pled_harness_types::TranscriptKind::Notice { level, text } = &item.kind else {
                return None;
            };
            (*level == pled_harness_types::ToastLevel::Error && text.starts_with("turn failed:"))
                .then(|| {
                    AcpError::Client(ClientError::Daemon(
                        text.strip_prefix("turn failed: ")
                            .unwrap_or(text)
                            .to_string(),
                    ))
                })
        })
    }
}
