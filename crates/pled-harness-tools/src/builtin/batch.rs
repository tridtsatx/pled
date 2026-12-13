//! `batch`: several independent read-only ops in one call (spec §7).
//!
//! Ops resolve through `ctx.tools` — the agent's live registry — so a tool
//! disabled via `tools.<name>.enabled = false` fails inside a batch exactly as
//! it would standalone. `bash` ops must additionally satisfy
//! `pled_harness_risk::is_side_effect_free` — the ops run side by side, so a read
//! that only Plan mode's looser `is_read_only` admits (a `sed` script, `xargs`,
//! `cargo metadata`) is refused; instead of bash's own per-call permission the
//! batch asks once for the whole set through a single `PermissionDraft` that
//! lists every op, carrying the max risk across the commands.

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};

use super::bash::{BashInput, run_authorized};
use super::helpers::{parse_input, preview_body};
use crate::host::{PermissionDraft, PermissionSubject};
use crate::read_delivery::ReadDelivery;
use crate::registry::{MAX_TOOL_OUTPUT_BYTES, cap_output_bytes};
use crate::{DefinitionCache, Tool, ToolCtx, ToolError, ToolKind, ToolOutput};

pub const NAME: &str = "batch";

/// Model-facing description; see `prompts/batch.md` for the convention.
const DESCRIPTION: &str = include_str!("../prompts/batch.md");

/// Hard cap on ops per call.
const MAX_OPS: usize = 8;

/// Hard cap on the serialized `ops` array. Eight ops of a few hundred bytes are
/// the normal shape; a model that ships megabytes of inline payloads is not
/// exploring, and each op is cloned per dispatch.
const MAX_OPS_BYTES: usize = 256 * 1024;

/// Headroom kept inside the call's output budget for the closing note and the
/// tally line, so the last op is never dropped just to make room for them.
const CUT_NOTE_RESERVE: usize = 96;
/// Length of `truncate_head_tail`'s marker line (`[... N characters truncated ...]`
/// and its blank lines) with a seven-digit count.
const CUT_MARKER_CHARS: usize = 48;

/// Read-only tools an op may invoke. `bash` is further restricted to commands
/// passing `pled_harness_risk::is_side_effect_free` (a subset of what Plan mode
/// allows).
const ALLOWED_OPS: &[&str] = &["read", "grep", "glob", "ls", "symbols", "bash"];

#[derive(Default)]
pub struct BatchTool {
    definition: DefinitionCache,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct BatchInput {
    ops: Vec<Value>,
}

/// One op after normalization and validation.
enum PreparedOp {
    Ready {
        /// Short signature for result headers and the prompt's first line.
        label: String,
        name: String,
        input: Value,
        /// Set for bash ops only.
        risk: Option<pled_harness_risk::RiskAssessment>,
    },
    Rejected {
        label: String,
        reason: String,
    },
}

struct OpResult {
    label: String,
    ok: bool,
    text: String,
    reads: ReadDelivery,
}

#[async_trait]
impl Tool for BatchTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        DESCRIPTION.trim()
    }
    fn definition_cache(&self) -> Option<&DefinitionCache> {
        Some(&self.definition)
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["ops"],
            "properties": {
                "ops": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": MAX_OPS,
                    "items": {
                        "type": "object",
                        "required": ["tool", "input"],
                        "properties": {
                            "tool": {"type": "string", "enum": ALLOWED_OPS},
                            "input": {"type": "object", "description": "Arguments for that tool, same shape as a direct call."}
                        }
                    }
                }
            }
        })
    }

    /// ReadOnly so the batch joins the concurrent chunk; the Exec permission
    /// behaviour of shell ops comes from the explicit draft kind, not this.
    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }

    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        let args = parse_input::<BatchInput>(input)?;
        if args.ops.is_empty() {
            return Err(ToolError::invalid("`ops` is required (1..=8 operations)"));
        }
        if args.ops.len() > MAX_OPS {
            return Err(ToolError::invalid(format!(
                "batch accepts at most {MAX_OPS} operations, got {}",
                args.ops.len()
            )));
        }
        let mut ops_bytes = 0usize;
        for raw in &args.ops {
            ops_bytes = ops_bytes.saturating_add(
                serde_json::to_vec(raw)
                    .map(|bytes| bytes.len())
                    .unwrap_or(0),
            );
            if ops_bytes > MAX_OPS_BYTES {
                return Err(ToolError::invalid(format!(
                    "batch accepts at most {MAX_OPS_BYTES} bytes of operations, got more; \
                     call the tools one by one"
                )));
            }
        }

        let ops: Vec<PreparedOp> = args.ops.iter().map(|raw| prepare(raw, ctx)).collect();

        // One confirmation for the whole batch — the first detail line doubles
        // as the AllowSession cache key, so it must cover every op, not just
        // the count.
        if ops
            .iter()
            .any(|op| matches!(op, PreparedOp::Ready { name, .. } if name.as_str() == "bash"))
        {
            ask_batch_permission(&ops, ctx).await?;
        }

        // Each op may use the whole budget; the shares are fitted once the results are
        // in (`fair_shares`): what a short result leaves goes to the long ones, so a
        // listing next to a big read does not cut the read to half the budget and send
        // the model back for the rest. The batch holds at most `MAX_OPS` results of one
        // budget each until then.
        let op_cap = ctx.output_cap_chars.max(1);

        // A lone shell op streams its output into the batch's own row, as a
        // `bash` call would; several would interleave there, so they do not.
        let shell_ops = ops
            .iter()
            .filter(|op| matches!(op, PreparedOp::Ready { name, .. } if name.as_str() == "bash"))
            .count();
        let live_row = (shell_ops == 1).then(|| ctx.call_id.clone());
        let futures = ops.into_iter().map(|op| {
            let ctx = ctx.clone();
            let live_row = live_row.clone();
            async move { run_op(op, &ctx, op_cap, live_row).await }
        });
        let mut results = futures::future::join_all(futures)
            .await
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;

        let total = results.len();
        let succeeded = results.iter().filter(|r| r.ok).count();
        let failed = total - succeeded;

        let total_cap = ctx.output_cap_chars.min(MAX_TOOL_OUTPUT_BYTES);
        let summary = format!("\nBatch: {succeeded} succeeded, {failed} failed");
        let body_cap = total_cap.saturating_sub(summary.len() + CUT_NOTE_RESERVE);
        // Each section's header and newline, and room for the cut marker
        // `truncate_head_tail` writes on top of the payload it keeps.
        let headers: usize = results
            .iter()
            .enumerate()
            .map(|(index, result)| header(index, &result.label).len() + 1 + CUT_MARKER_CHARS)
            .sum();
        let lens: Vec<usize> = results.iter().map(|r| r.text.chars().count()).collect();
        let shares = fair_shares(&lens, body_cap.saturating_sub(headers));
        for ((result, len), share) in results.iter_mut().zip(&lens).zip(shares) {
            if *len > share {
                result.text = result.reads.cap_chars(&result.text, share);
            }
        }
        let mut body = String::new();
        let mut reads = ReadDelivery::default();
        let mut dropped = 0usize;
        for (index, mut result) in results.into_iter().enumerate() {
            let header = header(index, &result.label);
            if body.len() + header.len() >= body_cap {
                dropped = total - index;
                break;
            }
            body.push_str(&header);
            let room = body_cap - body.len();
            let start = body.len();
            let cut = result.text.len() > room;
            body.push_str(&result.reads.cap_bytes(result.text, room));
            reads.append(result.reads, start);
            if cut {
                dropped = total - index;
                break;
            }
            body.push('\n');
        }
        if dropped > 0 {
            body.push_str(&format!(
                "\n[{dropped} more operation(s) dropped by the batch output budget]\n"
            ));
        }
        // Every shown section carries its own result: the tally adds something only
        // about failures or sections the budget dropped.
        if failed > 0 || dropped > 0 {
            body.push_str(&summary);
        }

        let preview = format!("{succeeded}/{total} ops ok\n{}", preview_body(&body));
        let content = reads.cap_bytes(body, total_cap).into_owned();
        let mut out = ToolOutput::text(content)
            .with_title(format!("Batch {total} ops"))
            .with_preview(preview);
        out.reads = reads;
        // Only a fully failed batch is an error; partial failures keep their
        // successful sections readable.
        out.is_error = failed == total;
        Ok(out)
    }
}

/// Accept `{tool, input}` plus the aliases models actually emit — `name` for
/// the tool, `parameters`/`args`/`arguments` for the input, and flat
/// `{tool, path}` shapes where non-structural keys fold into `input`.
fn normalize_op(raw: &Value) -> Result<(String, Value), String> {
    let Some(map) = raw.as_object() else {
        return Err("op must be an object".to_string());
    };
    let name = ["tool", "name"]
        .iter()
        .filter_map(|key| map.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .find(|s| !s.is_empty())
        .map(str::to_string);
    let mut input = ["input", "parameters", "args", "arguments"]
        .iter()
        .find_map(|key| map.get(*key).and_then(Value::as_object).cloned())
        .map(Value::Object)
        .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
    const STRUCTURAL: &[&str] = &["tool", "name", "input", "parameters", "args", "arguments"];
    for (key, value) in map {
        if !STRUCTURAL.contains(&key.as_str()) {
            input[key.as_str()] = value.clone();
        }
    }
    match name {
        Some(name) => Ok((name, input)),
        None => Err("op has no `tool` name".to_string()),
    }
}

fn prepare(raw: &Value, ctx: &ToolCtx) -> PreparedOp {
    let (name, input) = match normalize_op(raw) {
        Ok(pair) => pair,
        Err(reason) => {
            return PreparedOp::Rejected {
                label: "op".to_string(),
                reason,
            };
        }
    };
    let label = describe(&name, &input);

    if !ALLOWED_OPS.contains(&name.as_str()) {
        return PreparedOp::Rejected {
            label,
            reason: format!(
                "`{name}` is not allowed in batch (allowed: {})",
                ALLOWED_OPS.join(", ")
            ),
        };
    }
    // A disabled tool is absent from the agent's registry — the batch must not
    // resurrect it.
    if ctx.tools.get(&name).is_none() {
        return PreparedOp::Rejected {
            label,
            reason: format!("`{name}` is disabled or not registered in this session"),
        };
    }
    if name == "bash" {
        let args: BashInput = match serde_json::from_value(input.clone()) {
            Ok(args) => args,
            Err(e) => {
                return PreparedOp::Rejected {
                    label,
                    reason: format!("invalid bash input: {e}"),
                };
            }
        };
        if args.command.trim().is_empty() {
            return PreparedOp::Rejected {
                label,
                reason: "empty command".to_string(),
            };
        }
        // A batch is a synchronous fan-out; detaching a task would leave work
        // the caller never sees and bypass the result ordering.
        if args.background {
            return PreparedOp::Rejected {
                label,
                reason: "background tasks are not allowed in batch".to_string(),
            };
        }
        if !pled_harness_risk::is_side_effect_free(&args.command) {
            return PreparedOp::Rejected {
                label,
                reason: format!(
                    "not a plain read-only command (batch ops run side by side): {}",
                    args.command
                ),
            };
        }
        return PreparedOp::Ready {
            label,
            name,
            input,
            risk: Some(pled_harness_risk::classify(&args.command, &ctx.cwd)),
        };
    }
    PreparedOp::Ready {
        label,
        name,
        input,
        risk: None,
    }
}

/// The single permission request covering every runnable op. `Exec` kind makes
/// the mode/risk matrix see this as a shell call; the max risk across commands
/// decides Ask/Allow/Deny.
async fn ask_batch_permission(ops: &[PreparedOp], ctx: &ToolCtx) -> Result<(), ToolError> {
    let runnable: Vec<&PreparedOp> = ops
        .iter()
        .filter(|op| matches!(op, PreparedOp::Ready { .. }))
        .collect();
    let max_risk = ops
        .iter()
        .filter_map(|op| match op {
            PreparedOp::Ready { risk, .. } => risk.as_ref().map(|a| a.level),
            PreparedOp::Rejected { .. } => None,
        })
        .max();

    let summary = runnable
        .iter()
        .map(|op| match op {
            PreparedOp::Ready { label, .. } => label.clone(),
            PreparedOp::Rejected { label, .. } => label.clone(),
        })
        .collect::<Vec<_>>()
        .join("; ");

    let mut detail = format!("{summary}\n\n{} operation(s):", runnable.len());
    for (index, op) in runnable.iter().enumerate() {
        let line = match op {
            PreparedOp::Ready { name, input, .. } => review_line(name, input),
            PreparedOp::Rejected { label, .. } => label.clone(),
        };
        detail.push_str(&format!("\n{}. {line}", index + 1));
    }
    let risk_notes: Vec<String> = ops
        .iter()
        .filter_map(|op| match op {
            PreparedOp::Ready {
                risk: Some(assessment),
                input,
                ..
            } => assessment.summary().map(|summary| {
                let command = input
                    .get("command")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                format!("{command}: {summary}")
            }),
            PreparedOp::Ready { risk: None, .. } | PreparedOp::Rejected { .. } => None,
        })
        .collect();
    if !risk_notes.is_empty() {
        detail.push_str(&format!("\n\nRisk: {}", risk_notes.join("; ")));
    }

    let draft = PermissionDraft::new(
        ctx.agent.clone(),
        ctx.agent_name.clone(),
        ctx.call_id.clone(),
        format!("Batch of {} operation(s)", runnable.len()),
        detail,
        max_risk,
    )
    .with_tool(NAME, ToolKind::Exec)
    // The bash ops run without bash's own prompt, so the commands ride along
    // for the `bash:` deny rules.
    .with_subject(PermissionSubject::Commands(
        runnable
            .iter()
            .filter_map(|op| match op {
                PreparedOp::Ready { name, input, .. } if name == "bash" => input
                    .get("command")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                PreparedOp::Ready { .. } | PreparedOp::Rejected { .. } => None,
            })
            .collect(),
    ));
    ctx.host
        .request_permission(draft)
        .await
        .into_result("user denied the batch")
        .map(|_| ())
}

/// The header line of op `index` in the batch body.
fn header(index: usize, label: &str) -> String {
    format!("--- [{}] {label} ---\n", index + 1)
}

/// Max-min fair split of `budget` chars over results of `lens` chars: shortest first,
/// each takes its whole length or an equal part of what is left, whichever is smaller.
fn fair_shares(lens: &[usize], budget: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..lens.len()).collect();
    order.sort_by_key(|&index| lens[index]);
    let mut shares = vec![0; lens.len()];
    let mut left = budget;
    for (done, &index) in order.iter().enumerate() {
        let share = (left / (lens.len() - done)).min(lens[index]);
        shares[index] = share;
        left -= share;
    }
    shares
}

/// Runs one op with `op_cap` (the whole call's budget) as its output cap; the batch
/// fits the shares afterwards.
async fn run_op(
    op: PreparedOp,
    ctx: &ToolCtx,
    op_cap: usize,
    live_row: Option<pled_harness_types::CallId>,
) -> Result<OpResult, ToolError> {
    match op {
        PreparedOp::Rejected { label, reason } => Ok(OpResult {
            label,
            ok: false,
            text: cap_output_bytes(format!("Error: {reason}"), MAX_TOOL_OUTPUT_BYTES).into_owned(),
            reads: ReadDelivery::default(),
        }),
        PreparedOp::Ready {
            label, name, input, ..
        } => {
            let _worker = ctx
                .tools
                .acquire_worker(&ctx.session, &ctx.agent, &ctx.cancel)
                .await?;
            let tool = ctx.tools.get(&name);
            let kind = tool
                .as_ref()
                .map(|tool| tool.kind())
                .unwrap_or(ToolKind::ReadOnly);
            let mut sub_ctx = ctx.clone().with_tool(name.clone(), kind);
            sub_ctx.output_cap_chars = op_cap;
            let result = if name == "bash" {
                match parse_input::<BashInput>(input) {
                    Ok(args) => {
                        tokio::select! {
                            biased;
                            _ = ctx.cancel.cancelled() => return Err(ToolError::Cancelled),
                            result = run_authorized(args, &sub_ctx, live_row) => result,
                        }
                    }
                    Err(err) => Err(err),
                }
            } else {
                match tool {
                    Some(tool) => {
                        tokio::select! {
                            biased;
                            _ = ctx.cancel.cancelled() => return Err(ToolError::Cancelled),
                            result = tool.call(input, &sub_ctx) => result,
                        }
                    }
                    None => Err(ToolError::failed(format!(
                        "tool `{name}` became unavailable"
                    ))),
                }
            };
            match result {
                Ok(mut out) => {
                    let text = if out.content.len() <= op_cap {
                        out.content
                    } else {
                        out.reads.cap_chars(&out.content, op_cap)
                    };
                    Ok(OpResult {
                        label,
                        ok: !out.is_error,
                        text: out
                            .reads
                            .cap_bytes(text, MAX_TOOL_OUTPUT_BYTES)
                            .into_owned(),
                        reads: out.reads,
                    })
                }
                Err(ToolError::Cancelled) => Err(ToolError::Cancelled),
                Err(err) => Ok(OpResult {
                    label,
                    ok: false,
                    text: cap_output_bytes(format!("Error: {err}"), MAX_TOOL_OUTPUT_BYTES)
                        .into_owned(),
                    reads: ReadDelivery::default(),
                }),
            }
        }
    }
}

/// Short op signature for result headers (truncated at 80 chars).
fn describe(name: &str, input: &Value) -> String {
    let raw = review_line(name, input);
    raw.chars().take(80).collect()
}

/// Full op signature for the permission detail — commands are shown whole so
/// the review sees exactly what runs.
fn review_line(name: &str, input: &Value) -> String {
    let get = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or_default();
    match name {
        "read" => format!("read {}", get("path")),
        "grep" => format!("grep \"{}\"", get("pattern")),
        "glob" => format!("glob \"{}\"", get("pattern")),
        "ls" => {
            let path = get("path");
            format!("ls {}", if path.is_empty() { "." } else { path })
        }
        "bash" => format!("bash: {}", get("command")),
        other => format!("{other} {}", get("path")).trim_end().to_string(),
    }
}

#[cfg(test)]
#[path = "batch_tests.rs"]
mod batch_tests;
