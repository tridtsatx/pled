//! Streaming [`futures::Stream`] adapter for one active Antigravity ACP turn.

use std::collections::{HashSet, VecDeque};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use futures::Stream;

use crate::antigravity::LOGIN_HINT;
use crate::antigravity::TransportInner;
use crate::antigravity::events::{map_prompt_response, map_session_update};
use crate::antigravity::inbox::{TurnInbox, TurnMsg};
use crate::antigravity::rpc::RpcProcess;
use crate::{TransportError, TransportEvent};

pub(super) struct AntigravityTurnStream {
    inner: Arc<TransportInner>,
    local_id: u64,
    proc: Arc<RpcProcess>,
    prompt_id: u64,
    pending: VecDeque<TransportEvent>,
    inbox: Arc<TurnInbox>,
    tool_index: u32,
    native_tool_ids: HashSet<String>,
    finished: bool,
}

impl AntigravityTurnStream {
    pub(super) fn new(
        inner: Arc<TransportInner>,
        local_id: u64,
        proc: Arc<RpcProcess>,
        session_id: String,
        prompt_id: u64,
        inbox: Arc<TurnInbox>,
    ) -> Self {
        let mut pending = VecDeque::with_capacity(2);
        pending.push_back(TransportEvent::ExternalSessionId(session_id));
        Self {
            inner,
            local_id,
            proc,
            prompt_id,
            pending,
            inbox,
            tool_index: 0,
            native_tool_ids: HashSet::new(),
            finished: false,
        }
    }
}

impl Drop for AntigravityTurnStream {
    fn drop(&mut self) {
        self.proc.unregister_prompt(self.prompt_id);
        let overflow = self
            .inner
            .pool
            .on_turn_finished(self.local_id, self.inner.config.max_live);
        self.inner.pool.spawn_evictions(overflow);
    }
}

impl Stream for AntigravityTurnStream {
    type Item = Result<TransportEvent, TransportError>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if let Some(ev) = this.pending.pop_front() {
            return Poll::Ready(Some(Ok(ev)));
        }
        if this.finished {
            return Poll::Ready(None);
        }

        loop {
            match this.inbox.poll_pop(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(msg)) => {
                    this.finished = true;
                    return Poll::Ready(Some(Err(TransportError::Protocol(msg.to_string()))));
                }
                Poll::Ready(Ok(None)) => {
                    this.finished = true;
                    return Poll::Ready(None);
                }
                Poll::Ready(Ok(Some(TurnMsg::Update(update)))) => {
                    this.pending.extend(map_session_update(
                        &update,
                        &mut this.tool_index,
                        &mut this.native_tool_ids,
                    ));
                    if let Some(ev) = this.pending.pop_front() {
                        return Poll::Ready(Some(Ok(ev)));
                    }
                }
                Poll::Ready(Ok(Some(TurnMsg::PromptDone(Ok(result))))) => {
                    this.finished = true;
                    return Poll::Ready(Some(map_prompt_response(&result)));
                }
                Poll::Ready(Ok(Some(TurnMsg::PromptDone(Err(err))))) => {
                    this.finished = true;
                    return Poll::Ready(Some(Err(err.into_transport_error(LOGIN_HINT))));
                }
            }
        }
    }
}
