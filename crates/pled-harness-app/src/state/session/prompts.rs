//! Prompt batches, in-flight message tickets, and bounded retry queues.

use pled_harness_types::Request;
use pled_harness_types::ids::ClientId;

use super::{SessionContext, SessionState, UserMessageInFlight};
use crate::state::transcript::TranscriptRender;

const RETRY_QUEUE_CAP: usize = 16;
const DEFERRED_SEQUENCE_CAP: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub struct PromptBatch {
    pub requests: Vec<Request>,
}

impl PromptBatch {
    pub fn single(request: Request) -> Self {
        Self {
            requests: vec![request],
        }
    }

    pub fn advance(&mut self, expected: &Request) -> bool {
        if self.requests.first() != Some(expected) {
            return false;
        }
        self.requests.remove(0);
        true
    }

    pub fn without_detach_turn(mut self) -> Self {
        if matches!(self.requests.first(), Some(Request::DetachTurn)) {
            self.requests.remove(0);
        }
        self
    }
}

impl<T: TranscriptRender, D> SessionState<T, D> {
    pub fn begin_user_message(
        &mut self,
        context: SessionContext,
        request: Request,
    ) -> UserMessageInFlight {
        let request = Self::with_client_message_id(request);
        self.begin_user_message_ticket(UserMessageInFlight {
            id: 0,
            context,
            request: request.clone(),
            sequence: PromptBatch::single(request),
            turn_generation: self.turn_generation,
        })
    }

    pub fn begin_steer_user_message(
        &mut self,
        context: SessionContext,
        request: Request,
    ) -> UserMessageInFlight {
        if self.turn_active {
            self.steer_turn_pending = true;
        }
        self.begin_user_message(context, request)
    }

    pub fn begin_user_message_sequence(
        &mut self,
        context: SessionContext,
        sequence: PromptBatch,
    ) -> Option<UserMessageInFlight> {
        let mut requests = sequence.requests;
        let index = requests
            .iter()
            .position(|request| matches!(request, Request::UserMessage { .. }))?;
        let request = Self::with_client_message_id(requests[index].clone());
        requests[index] = request.clone();
        Some(self.begin_user_message_ticket(UserMessageInFlight {
            id: 0,
            context,
            request,
            sequence: PromptBatch { requests },
            turn_generation: self.turn_generation,
        }))
    }

    fn begin_user_message_ticket(
        &mut self,
        mut ticket: UserMessageInFlight,
    ) -> UserMessageInFlight {
        self.next_user_message_id = self.next_user_message_id.wrapping_add(1);
        ticket.id = self.next_user_message_id;
        self.turn_boundary_pending = true;
        self.turn_cycle_observed = false;
        self.in_flight_user_messages.push_back(ticket.clone());
        self.user_msgs_in_flight = self.in_flight_user_messages.len();
        ticket
    }

    fn with_client_message_id(request: Request) -> Request {
        match request {
            Request::UserMessage {
                text,
                images,
                message_id,
                attachments,
                files,
            } => Request::UserMessage {
                text,
                images,
                attachments,
                files,
                message_id: message_id.or_else(|| Some(format!("gui-{}", ClientId::generate()))),
            },
            request => request,
        }
    }

    pub fn complete_user_message_step(
        &mut self,
        id: u64,
        request: &Request,
    ) -> Option<PromptBatch> {
        let position = self
            .in_flight_user_messages
            .iter()
            .position(|ticket| ticket.id == id)?;
        let ticket = &self.in_flight_user_messages[position];
        if !ticket.context.issued_by(self.generation) {
            // A ticket from a session that is gone still holds the prompt gate,
            // so it leaves the queue rather than staying in it.
            self.in_flight_user_messages.remove(position);
            self.user_msgs_in_flight = self.in_flight_user_messages.len();
            return None;
        }
        let ticket = &mut self.in_flight_user_messages[position];
        ticket
            .sequence
            .advance(request)
            .then(|| ticket.sequence.clone())
    }

    pub fn user_message_ticket(&self, id: u64) -> Option<UserMessageInFlight> {
        self.in_flight_user_messages
            .iter()
            .find(|ticket| ticket.id == id)
            .cloned()
    }

    pub fn finish_user_message(&mut self, id: u64, failed: bool) -> Option<Request> {
        let pos = self
            .in_flight_user_messages
            .iter()
            .position(|ticket| ticket.id == id)?;
        let ticket = self.in_flight_user_messages.remove(pos)?;
        self.user_msgs_in_flight = self.in_flight_user_messages.len();
        if !ticket.context.issued_by(self.generation) {
            return None;
        }
        if failed {
            self.steer_turn_pending = false;
            self.push_retry_batch(ticket.sequence.clone().without_detach_turn());
            if self.user_msgs_in_flight == 0 {
                self.turn_boundary_pending = false;
            }
        } else if self.user_msgs_in_flight == 0
            && self.turn_boundary_pending
            && !self.turn_active
            && ticket.turn_generation < self.turn_generation
            && self.turn_cycle_observed
        {
            self.turn_boundary_pending = false;
        } else if self.user_msgs_in_flight == 0
            && self.turn_boundary_pending
            && !self.turn_active
            && !self.turn_cycle_observed
        {
            self.resync_want = true;
            self.resync_from_prompt = true;
        }
        Some(ticket.request)
    }

    pub fn fail_in_flight_user_messages(&mut self) {
        let batches = std::mem::take(&mut self.in_flight_user_messages)
            .into_iter()
            .map(|ticket| ticket.sequence.without_detach_turn());
        for batch in batches {
            self.push_retry_batch(batch);
        }
        self.user_msgs_in_flight = 0;
        self.turn_boundary_pending = true;
        self.turn_cycle_observed = false;
    }

    fn push_retry_batch(&mut self, batch: PromptBatch) {
        if self.retry_requests.len() >= RETRY_QUEUE_CAP {
            self.retry_requests.pop_front();
        }
        self.retry_requests.push_back(batch);
    }

    pub fn take_retry_batch(&mut self) -> Option<PromptBatch> {
        if self.turn_active || self.user_msgs_in_flight > 0 || self.turn_boundary_pending {
            return None;
        }
        self.retry_requests.pop_front()
    }

    pub fn has_retry_request(&self) -> bool {
        !self.retry_requests.is_empty()
    }

    /// Drains every queued retry batch unconditionally (used by frontends that restore
    /// failed messages directly into the composer draft so pressing Enter resends them).
    pub fn drain_retry_batches(&mut self) -> Vec<PromptBatch> {
        std::mem::take(&mut self.retry_requests)
            .into_iter()
            .collect()
    }

    pub fn queue_sequence(&mut self, sequence: PromptBatch) -> bool {
        if self.pending_sequences.len() >= DEFERRED_SEQUENCE_CAP {
            return false;
        }
        self.pending_sequences.push_back(sequence);
        true
    }

    pub fn has_pending_sequence(&self) -> bool {
        !self.pending_sequences.is_empty()
    }

    pub fn drop_pending_detach_turns(&mut self) {
        for sequence in &mut self.pending_sequences {
            if matches!(sequence.requests.first(), Some(Request::DetachTurn)) {
                sequence.requests.remove(0);
            }
        }
    }

    pub fn take_pending_sequence(&mut self) -> Option<PromptBatch> {
        self.pending_sequences.pop_front()
    }
}
