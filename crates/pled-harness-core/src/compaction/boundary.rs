//! Choose a legal history fold boundary while preserving recent evidence and the active request.

use std::sync::Arc;

use pled_harness_types::{CallId, Message};

use super::shake::history_call;

/// Split history: everything except the last `keep_recent` messages (never splitting a
/// tool_use/tool_result pair) goes into the summary request.
///
/// A pure `keep_recent` tail is not always safe to fold away. On a long
/// session the last `keep_recent` messages can be a few tool calls, and the
/// user's actual request — "rename the config parser and update the callers" —
/// may be forty messages back behind them. A summary that drops it is worse than
/// no compaction: the agent resumes certain it was asked for something it was
/// never told. So the tail is scanned for messages that must survive on their
/// own terms (see [`move_cut_past_must_keep`]), and the cut moves *down* to
/// include them rather than folding them into a summary.
///
/// Both halves stay contiguous in history and the boundary is still a legal
/// tool_use/tool_result boundary, so the store's seq-based
/// `messages after upto_seq` reconstruction and provider-side pairing are
/// unaffected by how far down the cut moved.
pub fn split_for_compaction(
    messages: &[Arc<Message>],
    keep_recent: usize,
) -> (Vec<Arc<Message>>, Vec<Arc<Message>>) {
    let rows = messages
        .iter()
        .enumerate()
        .map(|(index, message)| (index as u64, message.clone()))
        .collect::<Vec<_>>();
    let cut = fold_boundary(&rows, keep_recent, Rescue::Mutating).cut;
    (messages[..cut].to_vec(), messages[cut..].to_vec())
}

pub(super) type HistoryRows = Vec<(u64, Arc<Message>)>;

/// The result of deciding where to cut: the two halves of history, plus the
/// request the summary prompt must carry when the cut folded it away.
pub struct CompactionSplit {
    pub to_summarize: HistoryRows,
    pub to_keep: HistoryRows,
    pub active_request: Option<ActiveRequest>,
}

#[cfg(test)]
pub(super) fn split_rows_for_compaction(
    rows: &[(u64, Arc<Message>)],
    keep_recent: usize,
) -> CompactionSplit {
    let MoveCutOutcome {
        cut,
        active_request,
    } = fold_boundary(rows, keep_recent, Rescue::Mutating);
    CompactionSplit {
        to_summarize: rows[..cut].to_vec(),
        to_keep: rows[cut..].to_vec(),
        active_request,
    }
}

pub(super) fn fold_boundary(
    rows: &[(u64, Arc<Message>)],
    keep_recent: usize,
    rescue: Rescue,
) -> MoveCutOutcome {
    if rows.len() <= keep_recent {
        return MoveCutOutcome {
            cut: 0,
            active_request: None,
        };
    }
    let requested_cut = rows.len().saturating_sub(keep_recent);
    let MoveCutOutcome {
        mut cut,
        active_request,
    } = move_cut_past_must_keep(rows, requested_cut, rescue);
    // Pull back to a legal boundary: the first kept message may not be a
    // `tool_result` whose `tool_use` was folded away, and an assistant message
    // carrying `tool_use` blocks may not be separated from the results that
    // answer them. Moving the cut down keeps the pair together at the cost of
    // keeping one more message than asked for.
    // `cut == rows.len()` (nothing kept) is already a legal boundary.
    while cut > 0 && cut < rows.len() {
        if rows[cut].1.role == pled_harness_types::Role::Tool
            || (rows[cut - 1].1.has_tool_uses()
                && cut < rows.len()
                && rows[cut].1.role == pled_harness_types::Role::Tool)
        {
            cut -= 1;
        } else {
            break;
        }
    }
    MoveCutOutcome {
        cut,
        active_request,
    }
}

/// The `tool_use` names whose results are worth keeping verbatim. A summary can
/// paraphrase "ran the tests" and lose which tests failed; the message carrying
/// the real output is the only copy there is.
///
/// A *failed* mutating call is included on the same reasoning as a successful
/// one — it is the record of a state the agent has to know it did not reach, and
/// the retry after it depends on that record.
const MUTATING_TOOLS: &[&str] = &[
    "edit",
    "write",
    "multi_edit",
    "bash",
    "bg",
    "cron",
    "monitor",
    "memory_write",
];

/// Whether the call `name` / `input` (a dispatcher envelope already opened) is one of
/// [`MUTATING_TOOLS`]: `memory` mutates by its `write` action, as `memory_write` did.
fn mutates(name: &str, input: &serde_json::Value) -> bool {
    MUTATING_TOOLS.contains(&name)
        || (name == pled_harness_tools::builtin::memory::NAME
            && input.get("action").and_then(serde_json::Value::as_str) == Some("write"))
}

/// The index of the newest user message — the request currently being executed. A
/// harness message (an injection, a `<state_update>`) is not a request.
pub(super) fn newest_user_index(rows: &[(u64, Arc<Message>)]) -> Option<usize> {
    rows.iter().rposition(|(_, message)| {
        message.role == pled_harness_types::Role::User
            && message.meta.kind == pled_harness_types::MessageKind::Normal
    })
}

/// The `call_id`s of every mutating `tool_use` in the history.
///
/// A `tool_result` carries only its `call_id`, so deciding whether *this* result
/// is worth keeping means knowing which tool answered it — and the answering
/// `tool_use` may sit many messages earlier. Hence one pass over the history up
/// front. It resolves dispatcher calls but never visits the result bodies.
fn mutating_call_ids(rows: &[(u64, Arc<Message>)]) -> std::collections::HashSet<CallId> {
    let mut ids = std::collections::HashSet::new();
    for (_, message) in rows {
        for (id, name, input) in message.tool_uses() {
            let (name, input) = history_call(name, input);
            if mutates(name, &input) {
                ids.insert(id.clone());
            }
        }
    }
    ids
}

/// How far `move_cut_past_must_keep` will reach below the requested cut to rescue
/// a *mutating tool result*. Twelve messages is roughly two or three tool-call
/// rounds: recent enough that the evidence is still what the agent is reasoning
/// about, bounded enough that a long session still compacts.
pub(super) const MAX_EXTRA_KEPT_MESSAGES: usize = 12;

/// Whether the cut may reach below the requested one to keep a recent mutating result
/// verbatim. A compaction that must fit a ceiling gives it up when the rescued tail alone
/// is too big to fit (see `fold`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rescue {
    Mutating,
    Off,
}

/// What the cut adjustment decided, and the request the summary must carry.
///
/// The split returns both because the two protection tiers are satisfied by
/// different mechanisms: the cut is what stops recent evidence from being
/// folded, while `active_request` is what keeps the executing request in play
/// once it is too far back to keep by moving a cut.
#[derive(Debug, Clone)]
pub(super) struct MoveCutOutcome {
    pub(super) cut: usize,
    pub(super) active_request: Option<ActiveRequest>,
}

/// Move `cut` down so protected messages are not left in the folded prefix.
///
/// The cut is *always* bounded: both tiers are answered within
/// `MAX_EXTRA_KEPT_MESSAGES` of the requested cut, so the kept tail cannot grow
/// with the length of the session. A protected message further back than that is
/// folded like anything else, and the request — the one message whose loss
/// changes *what the agent is doing* rather than *what it knows* — is carried by
/// [`ActiveRequest`] instead, pinned into the summary prompt. Honouring it by
/// moving the cut instead would pin every message between it and the cut: a
/// request forty messages back would keep forty messages, and a session that
/// compacts repeatedly would re-grow without ever shrinking.
fn move_cut_past_must_keep(
    rows: &[(u64, Arc<Message>)],
    cut: usize,
    rescue: Rescue,
) -> MoveCutOutcome {
    let mutating = mutating_call_ids(rows);
    let floor = match rescue {
        Rescue::Mutating => cut.saturating_sub(MAX_EXTRA_KEPT_MESSAGES),
        Rescue::Off => cut,
    };
    let mut result = cut;

    for (index, (_, message)) in rows.iter().enumerate() {
        if index >= result || index < floor {
            continue;
        }
        if message.role == pled_harness_types::Role::Tool
            && message.content.iter().any(|block| match block {
                pled_harness_types::ContentBlock::ToolResult { call_id, .. } => {
                    mutating.contains(call_id)
                }
                _ => false,
            })
        {
            result = index;
            break;
        }
    }

    if result < cut {
        log::debug!(
            "compaction: keeping {} extra messages to preserve recent mutating results \
             (oldest kept index {result}, requested cut {cut}, lookback floor {floor})",
            cut - result
        );
    }
    MoveCutOutcome {
        cut: result,
        // Only the newest user turn qualifies — see `newest_user_index`.
        active_request: newest_user_index(rows)
            .filter(|index| *index < cut)
            .map(|index| ActiveRequest(rows[index].1.clone())),
    }
}

/// The request the agent is executing, recovered from the rows being folded.
///
/// This is the other half of the "never lose the request" guarantee. Holding the
/// executing request out of the fold would mean holding everything between it and
/// the cut out too; instead it is one short message handed to the summariser as a
/// term of the task — restate it or the summary is wrong.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveRequest(Arc<Message>);

impl ActiveRequest {
    pub(super) fn text(&self) -> String {
        self.0.text().to_string()
    }
}
