//! `Request::ReadToolOutput`: a tool call's whole output, one bounded page at a time.
//!
//! What a call's result carries is capped (the model sees head and tail of a long command's
//! output, the call record keeps up to `tool_inspection::RESULT_CAP_BYTES`). A command's whole
//! output lives in its task's spool file for as long as the task manager holds the task: the
//! newest 256 finished tasks, until the session is cleared or deleted, never past
//! `exec.max_spool_bytes` per task. The call's record names that task
//! (`ToolInspectionRecord::output_task`), so a page is read from the spool when it is still
//! there, and from the stored result otherwise; the page says which (`ToolOutputPage::task`).
//! Nothing is cached here: one window of at most [`MAX_TOOL_OUTPUT_PAGE_BYTES`] is read and
//! dropped per request.

use std::sync::Arc;

use pled_harness_types::output_page::{PageCut, cut_page, first_line_end, page_size};
use pled_harness_types::{
    AgentId, CallId, MAX_TOOL_OUTPUT_PAGE_BYTES, TOOL_OUTPUT_PAGE_BYTES, TOOL_OUTPUT_TAIL, TaskId,
    ToolOutputPage,
};

use crate::session::Session;

/// One page of `call_id`'s output starting at byte `offset` (`TOOL_OUTPUT_TAIL`: the last
/// page); `Err` names the problem (an agent outside this session, or a call with no record).
pub(crate) async fn read_tool_output(
    session: &Arc<Session>,
    agent: &AgentId,
    call_id: &CallId,
    offset: u64,
    max_bytes: u32,
) -> Result<ToolOutputPage, String> {
    if session.agent(agent).is_none() {
        return Err(format!("agent not found: {agent}"));
    }
    let record = session
        .store
        .load_tool_inspection(&session.id, agent, call_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("unknown tool call: {call_id}"))?;
    let size = page_size(
        max_bytes,
        TOOL_OUTPUT_PAGE_BYTES,
        MAX_TOOL_OUTPUT_PAGE_BYTES,
    );

    if let Some(task) = record.output_task.as_ref()
        && session
            .tasks
            .info(task)
            .is_some_and(|info| info.session == session.id)
    {
        match read_spool(session, task, offset, size).await {
            Ok((window, from, total)) => {
                return Ok(page(
                    agent,
                    call_id,
                    Some(task.clone()),
                    &window,
                    from,
                    total,
                ));
            }
            // The spool is gone (evicted, swept, a restart that never hydrated it): the
            // stored result is what is left, and the page says so.
            Err(error) => log::debug!("tool output: spool of {task} unreadable: {error}"),
        }
    }

    let stored = record.result.unwrap_or_default().into_bytes();
    let total = stored.len() as u64;
    let from = window_start(offset, total, size);
    let begin = usize::try_from(from).map_or(stored.len(), |f| f.min(stored.len()));
    let window = &stored[begin
        ..stored
            .len()
            .min(begin.saturating_add(read_len(offset, size)))];
    let (window, from) = whole_lines(window, begin as u64, offset);
    Ok(page(agent, call_id, None, window, from, total))
}

/// Window of the spool, where it starts and the spool's size.
async fn read_spool(
    session: &Arc<Session>,
    task: &TaskId,
    offset: u64,
    size: usize,
) -> Result<(Vec<u8>, u64, u64), pled_harness_exec::ExecError> {
    // The size first: a tail page is placed from it.
    let total = session.tasks.read_window(task, 0, 0).await?.total;
    let from = window_start(offset, total, size);
    let window = session
        .tasks
        .read_window(task, from, read_len(offset, size))
        .await?;
    let (bytes, from) = whole_lines(&window.bytes, from, offset);
    Ok((bytes.to_vec(), from, window.total))
}

/// Where the read starts: the offset asked for, or for a tail page one byte before the last
/// `size` (the byte tells whether the window begins on a line).
pub(crate) fn window_start(offset: u64, total: u64, size: usize) -> u64 {
    if offset == TOOL_OUTPUT_TAIL {
        total.saturating_sub(size as u64 + 1)
    } else {
        offset
    }
}

/// Bytes read per page: the page size, and for a tail page the look-behind byte as well.
pub(crate) fn read_len(offset: u64, size: usize) -> usize {
    size + usize::from(offset == TOOL_OUTPUT_TAIL)
}

/// A tail window starts after the first line break it holds, so the page opens on a whole
/// line; a window of an ordinary offset is left as it is (`cut_page` bounds it).
pub(crate) fn whole_lines(window: &[u8], from: u64, offset: u64) -> (&[u8], u64) {
    if offset != TOOL_OUTPUT_TAIL || from == 0 {
        return (window, from);
    }
    // No break at all (one huge line): drop only the look-behind byte.
    let drop = first_line_end(window).max(1).min(window.len());
    (&window[drop..], from + drop as u64)
}

fn page(
    agent: &AgentId,
    call_id: &CallId,
    task: Option<TaskId>,
    window: &[u8],
    offset: u64,
    total: u64,
) -> ToolOutputPage {
    let PageCut {
        start,
        skip,
        len,
        next,
    } = cut_page(window, offset, total);
    ToolOutputPage {
        agent: agent.clone(),
        call_id: call_id.clone(),
        offset: start,
        next,
        total_bytes: total,
        task,
        text: String::from_utf8_lossy(&window[skip..skip + len]).into_owned(),
    }
}

#[cfg(test)]
#[path = "tool_output_tests.rs"]
mod tool_output_tests;
