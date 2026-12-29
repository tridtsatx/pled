//! One tool call of a turn: anti-poll guard, hooks, ZDR isolation, dispatch under the
//! turn's cancellation, and the result's transcript row and message.

use std::sync::Arc;
use std::time::{Duration, Instant};

use pled_harness_tools::ToolKind;
use pled_harness_tools::read_delivery::ReadDelivery;
use pled_harness_tools::registry::{MAX_TOOL_OUTPUT_BYTES, cap_output_bytes};
use pled_harness_types::{
    AgentStatus, CallId, Event, Message, ToolStatus, TranscriptItem, TranscriptKind,
};
use tokio_util::sync::CancellationToken;

use super::budget::{STILL_RUNNING_REMINDER, TurnBudget};
use crate::agent::Agent;
use crate::session::Session;

pub(super) struct ToolCallInfo {
    pub(super) call_id: CallId,
    pub(super) name: String,
    pub(super) input: serde_json::Value,
    pub(super) parse_err: Option<String>,
    pub(super) item_seq: u64,
    pub(super) title: String,
    pub(super) intent: Option<String>,
}

pub(crate) struct ToolOutcome {
    pub(crate) result: Message,
    pub(crate) interrupted: bool,
}

pub(super) async fn cancelled_outcome(
    session: &Arc<Session>,
    agent: &Agent,
    call: ToolCallInfo,
) -> ToolOutcome {
    let result = Message::tool_result(call.call_id.clone(), "cancelled", true);
    // The call never ran: persist the arguments and the cancellation BEFORE
    // the terminal event, so an immediate `GetToolCall` finds a row.
    // A failed save is logged, and the transcript still publishes — no fake
    // retry, no silent gap.
    let agent_id = agent.id();
    if let Err(error) = crate::tool_inspection::record_tool_call(
        session,
        &agent_id,
        &call.call_id,
        &call.name,
        &call.input,
        Some("cancelled"),
        true,
        &[],
        &[],
        None,
    )
    .await
    {
        log::warn!("tool inspection: {error}");
    }
    let item = TranscriptItem {
        seq: call.item_seq,
        agent: agent_id,
        ts_ms: pled_harness_types::now_ms(),
        kind: TranscriptKind::ToolCall {
            call_id: call.call_id,
            name: call.name,
            title: call.title,
            intent: call.intent,
            status: ToolStatus::Error,
            preview: "cancelled".to_string(),
            diff: None,
            duration_ms: None,
            task: None,
        },
    };
    agent
        .transcript
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .upsert(item.clone());
    session.events.emit(Event::ItemUpdated(item));
    ToolOutcome {
        result,
        interrupted: true,
    }
}

/// `Denied: <first sentence of the reason>` — one bounded line for the cell
/// preview so a long policy/hook note cannot stretch the row.
fn denied_preview(reason: &str) -> String {
    let first_sentence = reason
        .lines()
        .next()
        .unwrap_or("")
        .split(". ")
        .next()
        .unwrap_or("")
        .trim();
    let short: String = first_sentence.chars().take(80).collect();
    format!("Denied: {short}")
}

/// Call `tool` under `ctx.cancel`, holding one of the agent's worker slots for
/// the whole call unless the tool takes its own (`holds_own_workers`). A turn
/// asking for a hundred reads must not open a hundred fds at once; the slot is
/// released as soon as the call returns or the turn is cancelled.
///
/// Every `Tool::call` of the core runs here, so this is where its result loses
/// the daemon's known secrets (`crate::secrets`), before anything — history,
/// store, clients, hooks, the model — sees it, and where an input quoting one
/// of their labels is refused.
pub(crate) async fn call_bounded(
    tool: &Arc<dyn pled_harness_tools::Tool>,
    input: serde_json::Value,
    ctx: &pled_harness_tools::ToolCtx,
    holds_own_workers: bool,
    secrets: &pled_harness_exec::Redactor,
) -> Result<pled_harness_tools::ToolOutput, pled_harness_tools::ToolError> {
    crate::secrets::refuse_labelled_input(&secrets.current(), &input)?;
    let result = call_unredacted(tool, input, ctx, holds_own_workers).await;
    crate::secrets::redact_tool_result(&secrets.current(), result)
}

async fn call_unredacted(
    tool: &Arc<dyn pled_harness_tools::Tool>,
    input: serde_json::Value,
    ctx: &pled_harness_tools::ToolCtx,
    holds_own_workers: bool,
) -> Result<pled_harness_tools::ToolOutput, pled_harness_tools::ToolError> {
    let _worker = if holds_own_workers {
        None
    } else {
        Some(
            ctx.tools
                .acquire_worker(&ctx.session, &ctx.agent, &ctx.cancel)
                .await?,
        )
    };
    let call_fut = tool.call(input, ctx);
    tokio::select! {
        biased;
        _ = ctx.cancel.cancelled() => Err(pled_harness_tools::ToolError::Cancelled),
        res = call_fut => res,
    }
}

/// What the checks before dispatch decided for one call.
#[derive(Default)]
pub(super) struct Precheck {
    /// The call is refused before dispatch: the anti-poll guard turned a status
    /// poll of running work away.
    poll_denied: Option<String>,
    hook_denied: Option<String>,
    user_hook_block: Option<String>,
    /// An allowed status call on running work: its result says not to repeat it.
    poll_reminder: bool,
}

/// Everything before dispatch, in call order and before the call joins a
/// group: run the anti-poll guard, plugin `PreToolCall` hooks (which may
/// deny the call or rewrite its input) and `[hooks].pre_tool_use`. The turn
/// decides whether the call runs alongside its neighbours on the input these
/// leave, so a hook cannot turn a grouped read into a write.
///
/// A cancel while a hook runs leaves the rest undecided: the token is set,
/// and `run_single_tool` answers the call as cancelled.
pub(super) async fn precheck(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    cancel: &CancellationToken,
    budget: &TurnBudget,
    call: &mut ToolCallInfo,
) -> Precheck {
    log::debug!(
        "tool call start: session={} agent={} tool={} call_id={}",
        session.id,
        agent.id(),
        call.name,
        call.call_id
    );
    agent.set_status(AgentStatus::RunningTool, Some(call.title.clone()));
    session.events.emit(Event::AgentUpdated(agent.info()));
    let mut checks = Precheck::default();
    if cancel.is_cancelled() {
        return checks;
    }

    if call.parse_err.is_none() {
        match budget.check_poll(session, agent, &call.name, &call.input) {
            Ok(reminder) => checks.poll_reminder = reminder,
            Err(refusal) => checks.poll_denied = Some(refusal),
        }
    }

    if checks.poll_denied.is_none() && call.parse_err.is_none() {
        let event = pled_harness_plugin::HookEvent::pre_tool_call(
            pled_harness_tools::builtin::legacy::plugin_name(&call.name, &call.input),
            call.input.clone(),
            session.meta().cwd,
        );
        let hook = session.plugins.run_hooks(&event);
        let hook_result = tokio::select! {
            biased;
            _ = cancel.cancelled() => return checks,
            result = hook => result,
        };
        match hook_result {
            Ok(pled_harness_plugin::HookResult::Deny { reason }) => {
                checks.hook_denied = Some(reason);
            }
            Ok(pled_harness_plugin::HookResult::ModifyInput(new_input)) => {
                call.input = new_input;
            }
            Ok(pled_harness_plugin::HookResult::Continue) => {}
            Err(e) => {
                checks.hook_denied = Some(format!("plugin hook error: {e}"));
            }
        }
    }

    // `[hooks].pre_tool_use` runs after plugin hooks so it sees the final
    // input; skipped when the call is already dead. Exit code 2 blocks the
    // call and the hook's stderr goes back to the model as the tool error.
    if checks.poll_denied.is_none() && checks.hook_denied.is_none() && call.parse_err.is_none() {
        let hook = crate::hooks::pre_tool_use(session, agent, &call.name, &call.input);
        let decision = tokio::select! {
            biased;
            _ = cancel.cancelled() => return checks,
            decision = hook => decision,
        };
        match decision {
            crate::hooks::PreToolDecision::Allow => {}
            crate::hooks::PreToolDecision::Block(reason) => checks.user_hook_block = Some(reason),
        }
    }
    checks
}

/// Dispatch one call that went through [`precheck`], and turn the outcome
/// into its transcript row and result message.
pub(super) async fn run_single_tool(
    session: Arc<Session>,
    agent: Arc<Agent>,
    cancel: CancellationToken,
    registry_snapshot: pled_harness_tools::ToolRegistry,
    call: ToolCallInfo,
    checks: Precheck,
) -> ToolOutcome {
    if cancel.is_cancelled() {
        return cancelled_outcome(&session, &agent, call).await;
    }
    let Precheck {
        poll_denied,
        hook_denied,
        user_hook_block,
        poll_reminder,
    } = checks;
    let tool_opt = registry_snapshot.get(&call.name);
    let tool_registered = tool_opt.is_some();

    // ZDR hard isolation: network tools (webfetch/websearch bypass the
    // permission gate) and every MCP call (`<server>__<tool>`, `__resource`)
    // are denied before dispatch. Checked here, not in `gate`, because MCP
    // tools reach the registry by name rather than by `ToolKind`.
    let zdr_block = if session.zdr_active()
        && (tool_opt.as_ref().map(|t| t.kind()) == Some(ToolKind::Network)
            || call.name.contains("__"))
    {
        Some(format!(
            "zdr_blocked: {} is disabled while zero-data-retention is active",
            call.name
        ))
    } else {
        None
    };

    let host = Arc::new(crate::host::SessionHost {
        session: session.clone(),
        agent: agent.id(),
    });
    let ctx = pled_harness_tools::ToolCtx {
        session: session.id.clone(),
        agent: agent.id(),
        agent_name: agent.info().name,
        call_id: call.call_id.clone(),
        cwd: session.meta().cwd.clone(),
        mode: session.meta().mode,
        host,
        cancel: cancel.clone(),
        output_cap_chars: session.config.context.tool_output_cap_chars,
        exec_yield_after: Duration::from_secs(session.config.exec.yield_after_secs),
        exec_default_timeout: Duration::from_secs(session.config.exec.default_timeout_secs),
        tool_name: Some(call.name.clone()),
        tool_kind: tool_opt.as_ref().map(|t| t.kind_of(&call.input)),
        tools: registry_snapshot,
    };

    // Style guard: remember the file as it was, so the lines this call adds can be
    // checked once it succeeded (see `crate::style_guard`).
    let guard_snapshot = if poll_denied.is_none()
        && hook_denied.is_none()
        && user_hook_block.is_none()
        && zdr_block.is_none()
        && call.parse_err.is_none()
    {
        crate::style_guard::snapshot(&session, &call.name, &call.input).await
    } else {
        None
    };

    let start = Instant::now();
    // Images the tool returned (e.g. `read` on a picture); shown in the transcript and
    // sent to the model only when it accepts images.
    let mut tool_images: Vec<pled_harness_types::ImageRef> = Vec::new();
    // The task whose spool holds the whole output of a command the result cuts short.
    let mut output_task: Option<pled_harness_types::TaskId> = None;
    // Immutable before/after pairs of the files this call actually changed,
    // captured under the tools' write locks; empty when it changed none.
    let mut tool_files: Vec<pled_harness_tools::ToolFileSnapshot> = Vec::new();
    let mut reads = ReadDelivery::default();
    let (mut content, mut is_error, preview, diff, task, mut status) =
        if let Some(reason) = &poll_denied {
            (
                reason.clone(),
                true,
                denied_preview(reason),
                None,
                None,
                ToolStatus::Error,
            )
        } else if let Some(reason) = hook_denied {
            (
                format!("Permission denied: {reason}"),
                true,
                denied_preview(&reason),
                None,
                None,
                ToolStatus::Denied,
            )
        } else if let Some(reason) = user_hook_block {
            (
                reason,
                true,
                "Blocked by hook".to_string(),
                None,
                None,
                ToolStatus::Denied,
            )
        } else if let Some(reason) = zdr_block {
            let preview = denied_preview(&reason);
            (reason, true, preview, None, None, ToolStatus::Denied)
        } else if let Some(err) = call.parse_err {
            if err.starts_with(pled_harness_rules::STREAM_STOP_PREFIX) {
                // The stream was cut short by a style-guard rule: the text is already
                // the model-facing explanation.
                (
                    err,
                    true,
                    "Stopped by style guard".to_string(),
                    None,
                    None,
                    ToolStatus::Error,
                )
            } else if err.starts_with(crate::turn::stream::CUT_OFF_PREFIX) {
                // The output limit or the connection ended the call mid-arguments: the
                // text already tells the model to split the work.
                (
                    err,
                    true,
                    "Cut off by the output limit".to_string(),
                    None,
                    None,
                    ToolStatus::Error,
                )
            } else {
                (
                    format!("Invalid JSON arguments: {err}"),
                    true,
                    "Invalid JSON".to_string(),
                    None,
                    None,
                    ToolStatus::Error,
                )
            }
        } else {
            match tool_opt {
                Some(tool) => {
                    // `batch` takes one worker per op inside its own `run_op`, so
                    // the outer call must not take one: it would hold a permit for
                    // the whole batch while the batch's ops wait for permits.
                    let holds_own_workers = call.name == pled_harness_tools::builtin::batch::NAME;
                    session.git_mark.note_tool(tool.kind_of(&call.input));
                    let tool_res = call_bounded(
                        &tool,
                        call.input.clone(),
                        &ctx,
                        holds_own_workers,
                        session.tasks.redactor(),
                    )
                    .await;
                    match tool_res {
                        Ok(output) => {
                            reads = output.reads;
                            tool_images = output.images.clone();
                            output_task = output.output_task.clone().or(output.task.clone());
                            tool_files = output.files.clone();
                            // A task in the output runs in the background: started
                            // so, or handed over by the foreground wait, which is
                            // the one place that decides it (`wait_foreground`).
                            // The client still needs the row refreshed.
                            let status = if let Some(task_id) = output.task.as_ref() {
                                if let Some(tinfo) = session.tasks.info(task_id) {
                                    session.events.emit(Event::TaskUpdated(tinfo));
                                }
                                ToolStatus::Backgrounded
                            } else if output.is_error {
                                ToolStatus::Error
                            } else {
                                ToolStatus::Ok
                            };
                            // A tool that did not set a preview still gets a cell
                            // body: the bounded content itself.
                            let preview = if output.preview.is_empty() {
                                pled_harness_types::truncate_head_tail(
                                    &output.content,
                                    pled_harness_types::PREVIEW_CAP_CHARS,
                                )
                            } else {
                                output.preview
                            };
                            (
                                output.content,
                                output.is_error,
                                preview,
                                output.diff,
                                output.task,
                                status,
                            )
                        }
                        Err(pled_harness_tools::ToolError::Cancelled) => {
                            return cancelled_outcome(&session, &agent, call).await;
                        }
                        Err(pled_harness_tools::ToolError::Denied(reason)) => (
                            format!("Permission denied: {reason}"),
                            true,
                            denied_preview(&reason),
                            None,
                            None,
                            ToolStatus::Denied,
                        ),
                        Err(err) => (
                            err.to_string(),
                            true,
                            err.to_string(),
                            None,
                            None,
                            ToolStatus::Error,
                        ),
                    }
                }
                None => (
                    format!("unknown tool: {}", call.name),
                    true,
                    "unknown tool".to_string(),
                    None,
                    None,
                    ToolStatus::Error,
                ),
            }
        };

    if poll_reminder && !is_error {
        content.push_str(STILL_RUNNING_REMINDER);
    }
    if !is_error
        && let Some(snap) = guard_snapshot
        && let Some(found) = crate::style_guard::check_after_write(&session, &agent, snap).await
    {
        content.push_str(&found.block);
        if found.is_error {
            is_error = true;
            status = ToolStatus::Error;
        }
    }

    // The hooks and the model get different copies of this result; see
    // `split_result_for_consumers` for why that split exists.
    let (mut content, output_val) = split_result_for_consumers(
        content,
        is_error,
        session.config.context.tool_output_cap_chars,
        &mut reads,
    );
    // Fits `PREVIEW_CAP_CHARS` (16_000 chars) even for 4-byte UTF-8 while keeping
    // transcript cells and broadcast slots bounded; full output lives in tool inspections.
    const MAX_PREVIEW_BYTES: usize = 64 * 1024;
    let preview = cap_output_bytes(preview, MAX_PREVIEW_BYTES).into_owned();
    let duration_ms = start.elapsed().as_millis() as u64;
    log::debug!(
        "tool call result: session={} agent={} tool={} call_id={} status={:?} duration={}ms is_error={is_error}",
        session.id,
        agent.id(),
        call.name,
        call.call_id,
        status,
        duration_ms
    );

    crate::telemetry::tool_finished(
        &call.name,
        tool_registered,
        matches!(status, ToolStatus::Error),
    );

    if !cancel.is_cancelled() {
        let event = pled_harness_plugin::HookEvent::PostToolCall {
            name: pled_harness_tools::builtin::legacy::plugin_name(&call.name, &call.input),
            input: call.input.clone(),
            output: output_val.clone(),
        };
        let hook = session.plugins.run_hooks(&event);
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {},
            _ = hook => {},
        }
    }

    // `[hooks].post_tool_use` observes the outcome (denied and errored calls
    // included); it never blocks and hook stdout is ignored.
    if !cancel.is_cancelled() {
        let hook =
            crate::hooks::post_tool_use(&session, &agent, &call.name, &call.input, &output_val);
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {},
            _ = hook => {},
        }
    }

    // Persist the durable inspection record BEFORE the terminal event below:
    // the model message takes the capped copy (`content` came from
    // `split_result_for_consumers`), while the record keeps the uncapped hook
    // copy — the actual redacted result the hooks observe, never the preview
    // passed off as full output. A failed save is logged and the transcript
    // still publishes (truthful, no silent retry contract); shutdown ordering
    // is safe because the store write already completed by the time the event
    // fires, so no `settle_writes`-style tracking is needed for this path.
    let hook_text = output_val
        .get("content")
        .and_then(serde_json::Value::as_str)
        .unwrap_or(content.as_str())
        .to_string();
    if let Err(error) = crate::tool_inspection::record_tool_call(
        &session,
        &agent.id(),
        &call.call_id,
        &call.name,
        &call.input,
        Some(hook_text.as_str()),
        is_error,
        &tool_images,
        &tool_files,
        output_task.as_ref(),
    )
    .await
    {
        log::warn!("tool inspection: {error}");
    }
    let item = TranscriptItem {
        seq: call.item_seq,
        agent: agent.id(),
        ts_ms: pled_harness_types::now_ms(),
        kind: TranscriptKind::ToolCall {
            call_id: call.call_id.clone(),
            name: call.name,
            title: call.title,
            intent: call.intent,
            status,
            preview,
            diff,
            duration_ms: Some(duration_ms),
            task,
        },
    };
    agent
        .transcript
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .upsert(item.clone());
    session.events.emit(Event::ItemUpdated(item));

    // The model gets at most one text block it can actually see: images ride
    // the `Images` transcript item below for the human, and the provider
    // transport degrades them to placeholders when the model cannot.
    // Previously this branch cleared `tool_images` for a non-vision model,
    // which also hid the human's images; now only the model message drops
    // them, and the transcript item below still renders them.
    let mut model_images = tool_images.clone();
    let mut content = std::mem::take(&mut content);
    if !model_images.is_empty() {
        let route = agent.info().model;
        let accepts = match session.providers.resolve(&route).await {
            Ok(provider) => provider.model_info(&route.model).supports_vision,
            Err(_) => false,
        };
        if !accepts {
            content.push_str(&format!(
                "\n[{} image(s) not shown: model {} does not accept images]",
                model_images.len(),
                route.model
            ));
            model_images.clear();
        }
    }
    // Persisted images are published in commit order, once the result has
    // a message seq. Only human-only images need a transient cell here.
    if !tool_images.is_empty() && model_images.is_empty() {
        let images_seq = agent
            .transcript
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .next_seq();
        let images_item = TranscriptItem {
            seq: images_seq,
            agent: agent.id(),
            ts_ms: pled_harness_types::now_ms(),
            kind: TranscriptKind::Images {
                images: tool_images,
            },
        };
        agent
            .transcript
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .upsert(images_item.clone());
        session.events.emit(Event::ItemAdded(images_item));
    }
    // The result's handle and the counter line (`economy`): appended once, here, and
    // never edited afterwards.
    crate::economy::tag_result(&session, &agent, &mut content);
    let mut result =
        Message::tool_result_with_images(call.call_id, content, is_error, &model_images);
    if !is_error {
        result.meta.full_reads = reads.confirm(&ctx);
    }
    ToolOutcome {
        result,
        interrupted: cancel.is_cancelled(),
    }
}

/// Split one tool result between its two consumers, which have different needs.
///
/// Returns `(for_the_model, hook_payload)`.
///
/// **The model** is the consumer with a hard limit, and this is the one place
/// that enforces it for every tool (no tool caps its own result, and none can
/// be asked to skip the cap): head + tail to `cap_chars` characters
/// (`[context] tool_output_cap_chars`), whose marker names the dropped size —
/// the only thing that can tell it the result is a slice rather than a complete
/// one — and then `cap_output_bytes` as the byte backstop for a cap configured
/// beyond it.
///
/// **The hooks** are observers of what the tool actually did — a plugin writing
/// a transcript, a `[hooks].post_tool_use` matcher grepping for an error deep in
/// a 5 MiB log. Capping their copy at the model's cap made them blind to
/// exactly the oversized results they exist to catch. They get the uncut string,
/// plus `truncated_for_model_at_chars` / `truncated_for_model_at_bytes` when the
/// model's copy was cut, so a hook that wants the truth has it and one that wants
/// to reproduce the model's view can.
///
/// The second copy is made only when there is something to copy: the oversized
/// branch is the one that has to keep two versions, and the under-cap branch
/// moves `content` into the payload and gives the model a borrow of it back.
pub(super) fn split_result_for_consumers(
    content: String,
    is_error: bool,
    cap_chars: usize,
    reads: &mut ReadDelivery,
) -> (String, serde_json::Value) {
    // Bytes bound chars from above: a result within the cap in bytes is within it in chars.
    if content.len() <= cap_chars && content.len() <= MAX_TOOL_OUTPUT_BYTES {
        let model_content = content.clone();
        return (
            model_content,
            serde_json::json!({ "content": content, "is_error": is_error }),
        );
    }
    let by_chars = reads.cap_chars(&content, cap_chars);
    let cut_chars = content.chars().count() > cap_chars;
    let model_content = reads
        .cap_bytes(by_chars, MAX_TOOL_OUTPUT_BYTES)
        .into_owned();
    let mut payload = serde_json::json!({ "content": content, "is_error": is_error });
    if cut_chars {
        payload["truncated_for_model_at_chars"] = serde_json::json!(cap_chars);
    }
    if content.len() > MAX_TOOL_OUTPUT_BYTES {
        payload["truncated_for_model_at_bytes"] = serde_json::json!(MAX_TOOL_OUTPUT_BYTES);
    }
    (model_content, payload)
}
