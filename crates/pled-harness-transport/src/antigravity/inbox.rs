//! Non-blocking bounded per-turn event queue with delta coalescing.
//!
//! Ensures the shared stdout reader never awaits on a slow session consumer,
//! preventing head-of-line blocking and deadlocks in single-process ACP mode.

use std::collections::VecDeque;
use std::sync::Mutex as StdMutex;
use std::task::{Context, Poll, Waker};

use serde_json::Value;

use crate::antigravity::lock_unpoison;
use crate::antigravity::rpc_types::RpcError;

/// Maximum queued entries per active turn before overflow fails that turn alone.
pub(crate) const MAX_TURN_QUEUE_ITEMS: usize = 2048;
/// Maximum estimated queued JSON bytes per active turn (16 MiB).
pub(crate) const MAX_TURN_QUEUE_BYTES: usize = 16 * 1024 * 1024;

/// Items delivered in strict stdout order to an active turn stream.
#[derive(Debug)]
pub(crate) enum TurnMsg {
    Update(Value),
    PromptDone(Result<Value, RpcError>),
}

struct TurnInboxInner {
    queue: VecDeque<TurnMsg>,
    queued_bytes: usize,
    closed: bool,
    overflowed: bool,
    waker: Option<Waker>,
}

/// Bounded synchronous-write / async-read queue shared by `RpcProcess` and `TurnStream`.
pub(crate) struct TurnInbox {
    inner: StdMutex<TurnInboxInner>,
}

impl TurnInbox {
    pub(crate) fn new() -> Self {
        Self {
            inner: StdMutex::new(TurnInboxInner {
                queue: VecDeque::new(),
                queued_bytes: 0,
                closed: false,
                overflowed: false,
                waker: None,
            }),
        }
    }

    /// Pushes a `session/update` notification without blocking.
    ///
    /// Returns `false` if the queue is closed or overflowed (caller may unregister).
    pub(crate) fn push_update(&self, update: Value) -> bool {
        let (ok, waker) = {
            let mut inner = lock_unpoison(&self.inner);
            if inner.closed {
                return false;
            }
            let added_bytes = estimate_update_bytes(&update);
            if let Some(delta_text) = extract_coalescible_chunk(&update) {
                let can_coalesce = inner
                    .queue
                    .back()
                    .and_then(|back| match back {
                        TurnMsg::Update(v) => coalescible_kind(v),
                        TurnMsg::PromptDone(_) => None,
                    })
                    .is_some_and(|tail_kind| tail_kind == delta_text.0);
                if can_coalesce {
                    if inner.queued_bytes.saturating_add(delta_text.1.len()) > MAX_TURN_QUEUE_BYTES
                    {
                        trip_overflow(&mut inner);
                        (false, inner.waker.take())
                    } else if let Some(TurnMsg::Update(tail)) = inner.queue.back_mut()
                        && let Some(Value::String(merged)) =
                            tail.get_mut("content").and_then(|c| c.get_mut("text"))
                    {
                        merged.push_str(delta_text.1);
                        inner.queued_bytes = inner.queued_bytes.saturating_add(delta_text.1.len());
                        (true, inner.waker.take())
                    } else {
                        push_raw_update(&mut inner, update, added_bytes)
                    }
                } else {
                    push_raw_update(&mut inner, update, added_bytes)
                }
            } else {
                push_raw_update(&mut inner, update, added_bytes)
            }
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        ok
    }

    /// Pushes the terminal `PromptDone` event and closes further updates. Never blocks.
    pub(crate) fn finish(&self, result: Result<Value, RpcError>) {
        let waker = {
            let mut inner = lock_unpoison(&self.inner);
            if inner.closed {
                return;
            }
            inner.closed = true;
            inner.queue.push_back(TurnMsg::PromptDone(result));
            inner.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Pops the next message, or signals overflow/closed/pending.
    pub(crate) fn poll_pop(
        &self,
        cx: &mut Context<'_>,
    ) -> Poll<Result<Option<TurnMsg>, &'static str>> {
        let mut inner = lock_unpoison(&self.inner);
        if let Some(msg) = inner.queue.pop_front() {
            if let TurnMsg::Update(ref v) = msg {
                let est = estimate_update_bytes(v);
                inner.queued_bytes = inner.queued_bytes.saturating_sub(est);
            }
            return Poll::Ready(Ok(Some(msg)));
        }
        if inner.overflowed {
            inner.overflowed = false;
            return Poll::Ready(Err(
                "antigravity turn event queue overflow (>16 MiB or >2048 items)",
            ));
        }
        if inner.closed {
            return Poll::Ready(Ok(None));
        }
        inner.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

fn push_raw_update(
    inner: &mut TurnInboxInner,
    update: Value,
    added_bytes: usize,
) -> (bool, Option<Waker>) {
    if inner.queue.len() >= MAX_TURN_QUEUE_ITEMS
        || inner.queued_bytes.saturating_add(added_bytes) > MAX_TURN_QUEUE_BYTES
    {
        trip_overflow(inner);
        return (false, inner.waker.take());
    }
    inner.queued_bytes = inner.queued_bytes.saturating_add(added_bytes);
    inner.queue.push_back(TurnMsg::Update(update));
    (true, inner.waker.take())
}

fn trip_overflow(inner: &mut TurnInboxInner) {
    inner.overflowed = true;
    inner.closed = true;
    inner.queue.clear();
    inner.queued_bytes = 0;
}

fn coalescible_kind(update: &Value) -> Option<&'static str> {
    let kind = update.get("sessionUpdate").and_then(Value::as_str)?;
    let canonical = match kind {
        "agent_message_chunk" => "agent_message_chunk",
        "agent_thought_chunk" => "agent_thought_chunk",
        _ => return None,
    };
    let is_text = update
        .get("content")
        .and_then(|c| c.get("type"))
        .and_then(Value::as_str)
        == Some("text")
        && update
            .get("content")
            .and_then(|c| c.get("text"))
            .is_some_and(Value::is_string);
    is_text.then_some(canonical)
}

fn extract_coalescible_chunk(update: &Value) -> Option<(&'static str, &str)> {
    let kind = coalescible_kind(update)?;
    let text = update
        .get("content")
        .and_then(|c| c.get("text"))
        .and_then(Value::as_str)?;
    Some((kind, text))
}

fn estimate_update_bytes(value: &Value) -> usize {
    match value {
        Value::Null | Value::Bool(_) => 4,
        Value::Number(_) => 12,
        Value::String(s) => s.len() + 2,
        Value::Array(items) => items.iter().map(estimate_update_bytes).sum::<usize>() + 2,
        Value::Object(map) => {
            map.iter()
                .map(|(k, v)| k.len() + 3 + estimate_update_bytes(v))
                .sum::<usize>()
                + 2
        }
    }
}

#[cfg(test)]
mod tests {
    use std::task::Waker;

    use serde_json::json;

    use super::*;

    fn noop_poll(inbox: &TurnInbox) -> Poll<Result<Option<TurnMsg>, &'static str>> {
        let waker = Waker::noop();
        let mut cx = Context::from_waker(waker);
        inbox.poll_pop(&mut cx)
    }

    #[test]
    fn coalesces_adjacent_text_and_thought_chunks() {
        let inbox = TurnInbox::new();
        assert!(inbox.push_update(json!({
            "sessionUpdate": "agent_message_chunk",
            "content": { "type": "text", "text": "Hel" }
        })));
        assert!(inbox.push_update(json!({
            "sessionUpdate": "agent_message_chunk",
            "content": { "type": "text", "text": "lo!" }
        })));
        assert!(inbox.push_update(json!({
            "sessionUpdate": "agent_thought_chunk",
            "content": { "type": "text", "text": "hm" }
        })));
        inbox.finish(Ok(json!({ "stopReason": "end_turn" })));

        let Poll::Ready(Ok(Some(TurnMsg::Update(first)))) = noop_poll(&inbox) else {
            panic!("expected coalesced text update");
        };
        assert_eq!(first["content"]["text"], "Hello!");
        let Poll::Ready(Ok(Some(TurnMsg::Update(second)))) = noop_poll(&inbox) else {
            panic!("expected thought update");
        };
        assert_eq!(second["content"]["text"], "hm");
        assert!(matches!(
            noop_poll(&inbox),
            Poll::Ready(Ok(Some(TurnMsg::PromptDone(Ok(_)))))
        ));
        assert!(matches!(noop_poll(&inbox), Poll::Ready(Ok(None))));
    }

    #[test]
    fn overflows_without_blocking_when_item_cap_exceeded() {
        let inbox = TurnInbox::new();
        for i in 0..MAX_TURN_QUEUE_ITEMS {
            assert!(inbox.push_update(json!({
                "sessionUpdate": "usage_update",
                "used": i,
            })));
        }
        assert!(!inbox.push_update(json!({
            "sessionUpdate": "usage_update",
            "used": MAX_TURN_QUEUE_ITEMS,
        })));
        assert!(matches!(noop_poll(&inbox), Poll::Ready(Err(_))));
        assert!(matches!(noop_poll(&inbox), Poll::Ready(Ok(None))));
    }
}
