//! Page and replay bounded transcript history when loading a session.

use super::*;

pub(super) const HISTORY_PAGE_LIMIT: usize = 200;
pub(super) const MAX_HISTORY_PAGES: usize = 32;
const MAX_HISTORY_REPLAY_BYTES: usize = 4 * 1024 * 1024;

struct HistoryPageCursor {
    before: Option<u64>,
    first: u64,
    last: u64,
}

fn replay_item_bytes(item: &pled_harness_types::TranscriptItem) -> usize {
    match &item.kind {
        pled_harness_types::TranscriptKind::User { text }
        | pled_harness_types::TranscriptKind::Assistant { text, .. }
        | pled_harness_types::TranscriptKind::Reasoning { text, .. }
        | pled_harness_types::TranscriptKind::Notice { text, .. } => text.len(),
        pled_harness_types::TranscriptKind::ToolCall {
            name,
            title,
            preview,
            intent,
            ..
        } => name.len() + title.len() + preview.len() + intent.as_deref().map_or(0, str::len),
        pled_harness_types::TranscriptKind::Images { images } => {
            std::mem::size_of_val(images.as_slice())
        }
        pled_harness_types::TranscriptKind::Files { files } => files
            .iter()
            .map(|file| file.path.len() + file.name.len())
            .sum(),
        pled_harness_types::TranscriptKind::BashCommand {
            command, output, ..
        } => command.len() + output.len(),
        pled_harness_types::TranscriptKind::AgentMessage {
            subagent_name,
            text,
            reply,
            ..
        } => {
            let reply = match reply {
                Some(pled_harness_types::AgentReply::Answered { text }) => text.len(),
                Some(
                    pled_harness_types::AgentReply::Unanswered
                    | pled_harness_types::AgentReply::Failed
                    | pled_harness_types::AgentReply::Cancelled,
                )
                | None => 0,
            };
            subagent_name.len() + text.len() + reply
        }
        pled_harness_types::TranscriptKind::Permission(permission) => {
            permission.title.len() + permission.detail.len()
        }
        pled_harness_types::TranscriptKind::Question {
            question, answer, ..
        } => {
            question.question.len()
                + question.header.len()
                + answer
                    .as_ref()
                    .and_then(|answer| answer.free_text.as_deref())
                    .map_or(0, str::len)
        }
    }
}

async fn send_replayed_items<'a, I>(
    items: I,
    cwd: &Path,
    acp_session_id: &AcpSessionId,
    cx: &ConnectionTo<AcpClient>,
) -> Result<(), AcpError>
where
    I: IntoIterator<Item = &'a pled_harness_types::TranscriptItem>,
{
    for item in items {
        for update in transcript_item_to_session_updates(item, cwd) {
            cx.send_notification(SessionNotification::new(acp_session_id.clone(), update))
                .map_err(AcpError::Protocol)?;
        }
    }
    Ok(())
}

pub(super) async fn replay_history_pages(
    client: &Client,
    snapshot: &SessionSnapshot,
    acp_session_id: &AcpSessionId,
    cx: &ConnectionTo<AcpClient>,
) -> Result<(), AcpError> {
    let mut before_seq = None;
    let mut previous_seq = None;
    for item in snapshot
        .transcript
        .iter()
        .filter(|item| item.agent.is_main())
    {
        if previous_seq.is_some_and(|previous| previous >= item.seq) {
            return Err(AcpError::Internal("snapshot history is not ordered".into()));
        }
        if before_seq.is_none() {
            before_seq = Some(item.seq);
        }
        previous_seq = Some(item.seq);
    }
    let mut has_more = snapshot.has_more_history;
    let mut pages = Vec::new();
    let mut first_page_items = None;
    let mut replay_bytes = 0usize;
    let mut bounded = false;
    while has_more {
        if pages.len() >= MAX_HISTORY_PAGES || replay_bytes >= MAX_HISTORY_REPLAY_BYTES {
            bounded = true;
            break;
        }
        let current = client.event_context();
        if current.session.as_ref() != Some(&snapshot.meta.id) {
            return Err(AcpError::Client(ClientError::StaleSession));
        }
        let reply = client
            .request_session_for(
                current,
                Request::GetHistory {
                    agent: AgentId::main(),
                    before_seq,
                    limit: HISTORY_PAGE_LIMIT as u32,
                },
            )
            .await?;
        let pled_harness_types::Reply::History {
            agent,
            items,
            has_more: next,
        } = reply
        else {
            return Err(AcpError::Internal("history reply mismatch".into()));
        };
        if agent != AgentId::main() || items.len() > HISTORY_PAGE_LIMIT {
            return Err(AcpError::Internal("invalid history page".into()));
        }
        if items.is_empty() {
            if next {
                return Err(AcpError::Internal(
                    "history page is empty but claims more history".into(),
                ));
            }
            break;
        }
        let first = items[0].seq;
        let last = items[items.len() - 1].seq;
        if items.windows(2).any(|pair| pair[0].seq >= pair[1].seq)
            || before_seq.is_some_and(|before| first >= before || last >= before)
        {
            return Err(AcpError::Internal("history cursor did not advance".into()));
        }
        let page_bytes: usize = items.iter().map(replay_item_bytes).sum();
        replay_bytes = replay_bytes.saturating_add(page_bytes);
        if pages.is_empty() {
            first_page_items = Some(items);
        }
        pages.push(HistoryPageCursor {
            before: before_seq,
            first,
            last,
        });
        before_seq = Some(first);
        has_more = next;
    }
    if bounded {
        log::warn!(
            "ACP history replay for {} stopped after {} pages / {replay_bytes} bytes",
            snapshot.meta.id,
            pages.len()
        );
    }

    if pages.len() == 1 {
        if let Some(items) = first_page_items.as_deref() {
            send_replayed_items(items.iter(), &snapshot.meta.cwd, acp_session_id, cx).await?;
        }
    } else {
        for page in pages.into_iter().rev() {
            let current = client.event_context();
            if current.session.as_ref() != Some(&snapshot.meta.id) {
                return Err(AcpError::Client(ClientError::StaleSession));
            }
            let reply = client
                .request_session_for(
                    current,
                    Request::GetHistory {
                        agent: AgentId::main(),
                        before_seq: page.before,
                        limit: HISTORY_PAGE_LIMIT as u32,
                    },
                )
                .await?;
            let pled_harness_types::Reply::History {
                agent,
                items,
                has_more: _,
            } = reply
            else {
                return Err(AcpError::Internal("history reply mismatch".into()));
            };
            if agent != AgentId::main()
                || items.len() > HISTORY_PAGE_LIMIT
                || items.first().map(|item| item.seq) != Some(page.first)
                || items.last().map(|item| item.seq) != Some(page.last)
                || items.windows(2).any(|pair| pair[0].seq >= pair[1].seq)
                || items
                    .last()
                    .map(|item| item.seq)
                    .zip(page.before)
                    .is_some_and(|(last, before)| last >= before)
            {
                return Err(AcpError::Internal(
                    "history page changed during replay".into(),
                ));
            }
            send_replayed_items(&items, &snapshot.meta.cwd, acp_session_id, cx).await?;
        }
    }

    send_replayed_items(
        snapshot
            .transcript
            .iter()
            .filter(|item| item.agent.is_main()),
        &snapshot.meta.cwd,
        acp_session_id,
        cx,
    )
    .await
}
