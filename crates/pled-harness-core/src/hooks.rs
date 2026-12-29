//! User hooks (`[hooks]` in the config): shell commands fired on tool and
//! lifecycle events, Claude-Code-style.
//!
//! Each matching rule runs `<shell> -c <command>` (`sh` on Unix; `cmd.exe /c`,
//! or `%COMSPEC%`, on Windows) with context in `PLED_HOOK_*`
//! env vars and a JSON payload on stdin
//! (`{event, session_id, cwd, tool?, input?, paths?, globs?, output?}`).
//! `paths` (with `input`) lists every file the call names, complete, whatever
//! the tool's argument shape (`pled_harness_plugin::call_targets`: `multi_edit`'s
//! per-file entries, `batch` ops), absolute and lexically normalized against
//! `cwd` (symlinks not resolved): a guard checks it rather than `input.path`,
//! which such a call does not have. `globs` are the patterns of an `edit` across
//! files, whose files are only known once it runs; a guard that cannot judge a
//! glob should block the call.
//!
//! - `pre_tool_use` — before a tool call. Exit code 2 blocks the call and the
//!   hook's stderr goes back to the model as the tool error; any other nonzero
//!   exit only warns. Timeout or spawn failure is fail-open (allow + notice):
//!   a hanging guard is worse than a missed one.
//! - `post_tool_use` — after the call. A nonzero/timed-out result surfaces its
//!   stderr as a notice; it never blocks.
//! - `session_start`/`session_end`/`notification` — fire-and-forget.
//!
//! Hook failures never abort a turn: everything degrades to a transcript
//! notice or a log line.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use pled_harness_types::{AgentId, HookRule, ToastLevel};
use tokio::io::AsyncWriteExt;

use crate::agent::Agent;
use crate::session::Session;

/// Event names sent to hooks (`PLED_HOOK_EVENT` and the `event` stdin field).
pub const PRE_TOOL_USE: &str = "pre_tool_use";
pub const POST_TOOL_USE: &str = "post_tool_use";
pub const SESSION_START: &str = "session_start";
pub const SESSION_END: &str = "session_end";
pub const NOTIFICATION: &str = "notification";
pub const STOP: &str = "stop";
pub const USER_PROMPT_SUBMIT: &str = "user_prompt_submit";
pub const PRE_COMPACT: &str = "pre_compact";
pub const SUBAGENT_STOP: &str = "subagent_stop";

/// Maximum stop-hook continuations allowed per turn to prevent infinite loops.
pub const MAX_STOP_CONTINUATIONS: u32 = 3;

/// A hook's stdout/stderr beyond this is truncated before it reaches the model or a
/// notice (spec §6.4: everything model-visible is capped).
const STDERR_CAP: usize = 4_000;
const STDOUT_CAP: usize = 4_000;

/// The decision `pre_tool_use` hooks reached for one tool call.
pub enum PreToolDecision {
    Allow,
    /// A hook exited with code 2; the text goes to the model as the tool error.
    Block(String),
}

/// The decision `user_prompt_submit` hooks reached before `submit_lock`.
pub enum UserPromptDecision {
    /// Proceed, optionally appending captured hook stdout context for the model.
    Allow { context: Option<String> },
    /// A hook exited with code 2; reject the prompt with this reason.
    Block(String),
}

/// The decision `pre_compact` hooks reached before compaction.
pub enum PreCompactDecision {
    /// Proceed, optionally pinning captured hook stdout blocks in the summary.
    Proceed { pinned: Vec<String> },
    /// A hook exited with code 2 on a non-overflow compaction.
    Block(String),
}

/// Per-call context handed to a hook process.
struct HookCtx {
    event: &'static str,
    tool: Option<String>,
    session_id: String,
    cwd: PathBuf,
    input: Option<serde_json::Value>,
    output: Option<serde_json::Value>,
    extra: Option<serde_json::Map<String, serde_json::Value>>,
}

/// How a single hook process ended.
enum HookRun {
    Exited {
        code: i32,
        stdout: String,
        stderr: String,
    },
    /// Killed after `timeout_secs` (`kill_on_drop` does the kill).
    TimedOut { timeout_secs: u64 },
    /// Spawn or wait failure — the hook never really ran.
    Failed(String),
}

/// Rules of `rules` whose matcher accepts `tool`. `None` — lifecycle events
/// carry no tool name — only satisfies catch-all matchers, matched against the
/// empty string. A matcher written for a name the call had before its tool was merged
/// into another (`memory_write` is now `memory` with `action` `write`, see
/// `pled_harness_tools::builtin::legacy`) still matches: pass the call's `input`.
fn matching<'a>(
    rules: &'a [HookRule],
    tool: Option<&str>,
    input: Option<&serde_json::Value>,
) -> Vec<&'a HookRule> {
    let old = match (tool, input) {
        (Some(tool), Some(input)) => pled_harness_tools::builtin::legacy::old_names(tool, input),
        _ => Vec::new(),
    };
    let subject = tool.unwrap_or("");
    rules
        .iter()
        .filter(|rule| {
            matcher_matches(&rule.matcher, subject)
                || old.iter().any(|name| matcher_matches(&rule.matcher, name))
        })
        .collect()
}

/// Compiled matcher cache (G2): pattern text -> its regex, `None` for a pattern
/// that failed to compile (so the warning fires once per pattern, not per
/// evaluation). Cap: [`MATCHER_CACHE_CAP`] patterns, cleared when full. Owner:
/// this module. Invalidation: never needed, the key is the pattern text itself.
static COMPILED: LazyLock<Mutex<HashMap<String, Option<regex::Regex>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Patterns kept in [`COMPILED`].
const MATCHER_CACHE_CAP: usize = 256;

/// The compiled form of `pattern` (trimmed, non-catch-all), compiled at most once.
fn compiled_matcher(pattern: &str) -> Option<regex::Regex> {
    let mut cache = COMPILED.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(hit) = cache.get(pattern) {
        return hit.clone();
    }
    let compiled = match regex::Regex::new(pattern) {
        Ok(re) => Some(re),
        Err(e) => {
            log::warn!("invalid [hooks] matcher {pattern:?}: {e}");
            None
        }
    };
    if cache.len() >= MATCHER_CACHE_CAP {
        cache.clear();
    }
    cache.insert(pattern.to_string(), compiled.clone());
    compiled
}

/// Empty or `.*` matchers catch everything; anything else is a regex. An
/// invalid regex matches nothing (fail-open) and warns once (see [`COMPILED`]).
fn matcher_matches(matcher: &str, subject: &str) -> bool {
    let m = matcher.trim();
    if m.is_empty() || m == ".*" {
        return true;
    }
    compiled_matcher(m).is_some_and(|re| re.is_match(subject))
}

/// The JSON document piped to the hook's stdin.
fn stdin_payload(ctx: &HookCtx) -> serde_json::Value {
    let mut payload = serde_json::json!({
        "event": ctx.event,
        "session_id": ctx.session_id,
        "cwd": ctx.cwd,
    });
    if let Some(tool) = &ctx.tool {
        payload["tool"] = serde_json::Value::String(tool.clone());
    }
    if let Some(input) = &ctx.input {
        payload["input"] = input.clone();
        let targets = pled_harness_plugin::call_targets(input, &ctx.cwd);
        payload["paths"] = serde_json::json!(targets.paths);
        if !targets.globs.is_empty() {
            payload["globs"] = serde_json::json!(targets.globs);
        }
    }
    if let Some(output) = &ctx.output {
        payload["output"] = output.clone();
    }
    if let Some(extra) = &ctx.extra
        && let Some(obj) = payload.as_object_mut()
    {
        for (k, v) in extra {
            obj.insert(k.clone(), v.clone());
        }
    }
    payload
}

/// Spawn one rule and wait for it, capped at `timeout_secs` (minimum 1s so a
/// `0` cannot mean "never run"). Stdout is drained and ignored.
async fn run_rule(rule: &HookRule, ctx: &HookCtx) -> HookRun {
    // Windows: `cmd.exe /c` (or the configured shell), never a POSIX `/bin/sh`.
    let mut cmd = pled_harness_tools::shell_command(&rule.command);
    cmd.current_dir(&ctx.cwd)
        .env("PLED_HOOK_EVENT", ctx.event)
        .env("PLED_HOOK_SESSION", &ctx.session_id)
        .env("PLED_HOOK_CWD", &ctx.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    pled_harness_sys::hide_console_window_tokio(&mut cmd);
    if let Some(tool) = &ctx.tool {
        cmd.env("PLED_HOOK_TOOL", tool);
    }
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => return HookRun::Failed(e.to_string()),
    };
    if let Some(mut stdin) = child.stdin.take() {
        // A hook that never reads stdin sees EPIPE on our side — the write
        // result is deliberately ignored.
        let _ = stdin
            .write_all(stdin_payload(ctx).to_string().as_bytes())
            .await;
    }
    let timeout_secs = rule.timeout_secs.max(1);
    match tokio::time::timeout(Duration::from_secs(timeout_secs), child.wait_with_output()).await {
        Ok(Ok(out)) => HookRun::Exited {
            code: out.status.code().unwrap_or(-1),
            stdout: pled_harness_types::truncate_head_tail(
                String::from_utf8_lossy(&out.stdout).trim(),
                STDOUT_CAP,
            ),
            stderr: pled_harness_types::truncate_head_tail(
                String::from_utf8_lossy(&out.stderr).trim(),
                STDERR_CAP,
            ),
        },
        Ok(Err(e)) => HookRun::Failed(e.to_string()),
        Err(_) => HookRun::TimedOut { timeout_secs },
    }
}

/// One-line description of a non-OK hook result, for notices and logs.
fn describe_outcome(event: &str, command: &str, outcome: &HookRun) -> Option<String> {
    match outcome {
        HookRun::Exited { code: 0, .. } => None,
        HookRun::Exited { code, stderr, .. } if stderr.is_empty() => {
            Some(format!("{event} hook `{command}` exited {code}"))
        }
        HookRun::Exited { code, stderr, .. } => {
            Some(format!("{event} hook `{command}` exited {code}: {stderr}"))
        }
        HookRun::TimedOut { timeout_secs } => Some(format!(
            "{event} hook `{command}` timed out after {timeout_secs}s"
        )),
        HookRun::Failed(e) => Some(format!("{event} hook `{command}` failed to run: {e}")),
    }
}

/// Surface a hook problem as a transcript notice; hook failures never abort a
/// turn, so a warn item is as loud as they get.
fn warn_notice(session: &Session, agent: &Agent, text: String) {
    session.emit_notice(agent, ToastLevel::Warn, text);
}

/// Run the matching `pre_tool_use` rules; split from [`pre_tool_use`] so tests
/// need no `Session`. The first exit-2 wins; every other failure only warns.
async fn eval_pre(rules: &[HookRule], tool: &str, ctx: &HookCtx) -> (PreToolDecision, Vec<String>) {
    let mut warnings = Vec::new();
    for rule in matching(rules, Some(tool), ctx.input.as_ref()) {
        let outcome = run_rule(rule, ctx).await;
        if let HookRun::Exited {
            code: 2, stderr, ..
        } = &outcome
        {
            let reason = if stderr.is_empty() {
                format!(
                    "{PRE_TOOL_USE} hook `{}` blocked the call (exit 2)",
                    rule.command
                )
            } else {
                stderr.clone()
            };
            return (PreToolDecision::Block(reason), warnings);
        }
        if let Some(text) = describe_outcome(PRE_TOOL_USE, &rule.command, &outcome) {
            warnings.push(format!("{text}; call allowed"));
        }
    }
    (PreToolDecision::Allow, warnings)
}

/// Run the matching `post_tool_use` rules; every failure becomes a warning.
async fn eval_post(rules: &[HookRule], tool: &str, ctx: &HookCtx) -> Vec<String> {
    let mut warnings = Vec::new();
    for rule in matching(rules, Some(tool), ctx.input.as_ref()) {
        let outcome = run_rule(rule, ctx).await;
        if let Some(text) = describe_outcome(POST_TOOL_USE, &rule.command, &outcome) {
            warnings.push(text);
        }
    }
    warnings
}

/// `pre_tool_use` hooks for one tool call. Empty/absent config: zero overhead.
pub async fn pre_tool_use(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    tool: &str,
    input: &serde_json::Value,
) -> PreToolDecision {
    let rules = &session.config.hooks.pre_tool_use;
    if rules.is_empty() {
        return PreToolDecision::Allow;
    }
    let ctx = HookCtx {
        event: PRE_TOOL_USE,
        tool: Some(tool.to_string()),
        session_id: session.id.to_string(),
        cwd: session.meta().cwd,
        input: Some(input.clone()),
        output: None,
        extra: None,
    };
    let serial = agent.hook_lock.lock().await;
    let (decision, warnings) = eval_pre(rules, tool, &ctx).await;
    drop(serial);
    for text in warnings {
        warn_notice(session, agent, text);
    }
    decision
}

/// Does a finished `bash` call need a ledger refresh? Not when its command is on the
/// read-only allowlist (`pled_harness_risk::is_read_only`): that covers the in-process
/// utility pipelines (`[in-process]` results), which only read. A call without a
/// readable `command` refreshes.
fn refresh_needed(input: &serde_json::Value) -> bool {
    match input.get("command").and_then(serde_json::Value::as_str) {
        Some(command) => !pled_harness_risk::is_read_only(command),
        None => true,
    }
}

/// `post_tool_use` hooks for one finished tool call; warnings become notices.
pub async fn post_tool_use(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    tool: &str,
    input: &serde_json::Value,
    output: &serde_json::Value,
) {
    // A command may have changed files the ledger tracks: stat those (no tree walk)
    // and attribute what moved to the agent that ran it.
    if tool == "bash" && refresh_needed(input) {
        let info = agent.info();
        session
            .ledger
            .refresh_after_exec(&info.id, &info.name)
            .await;
    }
    let rules = &session.config.hooks.post_tool_use;
    if rules.is_empty() {
        return;
    }
    let ctx = HookCtx {
        event: POST_TOOL_USE,
        tool: Some(tool.to_string()),
        session_id: session.id.to_string(),
        cwd: session.meta().cwd,
        input: Some(input.clone()),
        output: Some(output.clone()),
        extra: None,
    };
    let serial = agent.hook_lock.lock().await;
    let warnings = eval_post(rules, tool, &ctx).await;
    drop(serial);
    for text in warnings {
        warn_notice(session, agent, text);
    }
}

/// Sessions whose `session_start` hooks already fired. The fire is lazy — on
/// the first turn, since the session-open path lives in `core/open.rs` — and
/// the set dedups the turns of one session and the main-agent rebuild a turn
/// detach performs. Entries stay for the daemon's lifetime (one id string per
/// session).
static SESSION_STARTED: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

/// Fire `session_start` hooks once per session, on its first turn.
/// Fire-and-forget: failures surface as notices, never block the turn.
pub fn session_start(session: &Arc<Session>, agent: &Arc<Agent>) {
    if session.config.hooks.session_start.is_empty() {
        return;
    }
    let already_fired = SESSION_STARTED
        .lock()
        .map(|mut fired| !fired.insert(session.id.to_string()))
        .unwrap_or(true);
    if already_fired {
        return;
    }
    let ctx = HookCtx {
        event: SESSION_START,
        tool: None,
        session_id: session.id.to_string(),
        cwd: session.meta().cwd,
        input: None,
        output: None,
        extra: None,
    };
    fire_detached(
        session,
        Some(agent),
        &session.config.hooks.session_start,
        ctx,
    );
}

/// Fire `session_end` hooks. Wired by the session-close path
/// (`Core::close_session`); fire-and-forget, failures are logged.
pub fn session_end(session: &Arc<Session>) {
    if session.config.hooks.session_end.is_empty() {
        return;
    }
    let ctx = HookCtx {
        event: SESSION_END,
        tool: None,
        session_id: session.id.to_string(),
        cwd: session.meta().cwd,
        input: None,
        output: None,
        extra: None,
    };
    fire_detached(session, None, &session.config.hooks.session_end, ctx);
}

/// Fire `notification` hooks for a permission request or user-question prompt.
/// `tool` is the tool the prompt is about, when there is one.
pub fn notification(session: &Arc<Session>, agent: &AgentId, tool: Option<String>) {
    if session.config.hooks.notification.is_empty() {
        return;
    }
    let ctx = HookCtx {
        event: NOTIFICATION,
        tool,
        session_id: session.id.to_string(),
        cwd: session.meta().cwd,
        input: None,
        output: None,
        extra: None,
    };
    fire_detached(
        session,
        session.agent(agent).as_ref(),
        &session.config.hooks.notification,
        ctx,
    );
}

/// Spawn the matching rules of `rules` on a detached task; each failure becomes
/// a notice on `agent`, or a log line when there is no agent to attach it to.
fn fire_detached(
    session: &Arc<Session>,
    agent: Option<&Arc<Agent>>,
    rules: &[HookRule],
    ctx: HookCtx,
) {
    let rules: Vec<HookRule> = matching(rules, ctx.tool.as_deref(), ctx.input.as_ref())
        .into_iter()
        .cloned()
        .collect();
    if rules.is_empty() {
        return;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        log::warn!("{} hooks skipped: no tokio runtime", ctx.event);
        return;
    };
    let session = session.clone();
    let agent = agent.cloned();
    handle.spawn(async move {
        for rule in &rules {
            let outcome = run_rule(rule, &ctx).await;
            if let Some(text) = describe_outcome(ctx.event, &rule.command, &outcome) {
                match &agent {
                    Some(agent) => warn_notice(&session, agent, text),
                    None => log::warn!("{text}"),
                }
            }
        }
    });
}

fn block_reason(event: &str, command: &str, stderr: &str, verb: &str) -> String {
    if stderr.is_empty() {
        format!("{event} hook `{command}` blocked {verb} (exit 2)")
    } else {
        stderr.to_string()
    }
}

fn extra_ctx(
    event: &'static str,
    session: &Session,
    extra: serde_json::Map<String, serde_json::Value>,
) -> HookCtx {
    HookCtx {
        event,
        tool: None,
        session_id: session.id.to_string(),
        cwd: session.meta().cwd,
        input: None,
        output: None,
        extra: Some(extra),
    }
}

async fn eval_stop(rules: &[HookRule], ctx: &HookCtx, count: u32) -> (Option<String>, Vec<String>) {
    let matched = matching(rules, None, None);
    if matched.is_empty() {
        return (None, Vec::new());
    }
    if count >= MAX_STOP_CONTINUATIONS {
        return (
            None,
            vec![format!(
                "{STOP} hook continuation cap reached ({MAX_STOP_CONTINUATIONS}); stop allowed"
            )],
        );
    }
    let mut warnings = Vec::new();
    for rule in matched {
        let outcome = run_rule(rule, ctx).await;
        if let HookRun::Exited {
            code: 2, stderr, ..
        } = &outcome
        {
            return (
                Some(block_reason(STOP, &rule.command, stderr, "stop")),
                warnings,
            );
        }
        if let Some(text) = describe_outcome(STOP, &rule.command, &outcome) {
            warnings.push(format!("{text}; stop allowed"));
        }
    }
    (None, warnings)
}

/// Evaluate `stop` (alias `turn_end`) hooks at Point B of a turn loop.
/// Returns `Some(continuation_prompt)` when a hook exits with code 2 and
/// `continuation_count < MAX_STOP_CONTINUATIONS`; otherwise `None`.
pub(crate) async fn run_stop_hook(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    last_assistant_text: &str,
    stop_reason: &str,
    continuation_count: u32,
) -> Option<String> {
    let rules = &session.config.hooks.stop;
    if rules.is_empty() {
        return None;
    }
    let mut extra = serde_json::Map::new();
    extra.insert("agent_id".into(), serde_json::json!(agent.id().as_str()));
    extra.insert(
        "last_assistant_text".into(),
        serde_json::json!(pled_harness_types::truncate_head_tail(
            last_assistant_text,
            STDOUT_CAP
        )),
    );
    extra.insert("stop_reason".into(), serde_json::json!(stop_reason));
    extra.insert(
        "continuation_count".into(),
        serde_json::json!(continuation_count),
    );
    let ctx = extra_ctx(STOP, session, extra);
    let serial = agent.hook_lock.lock().await;
    let (continuation, warnings) = eval_stop(rules, &ctx, continuation_count).await;
    drop(serial);
    for text in warnings {
        warn_notice(session, agent, text);
    }
    continuation
}

/// Point B helper: runs [`run_stop_hook`], persists the continuation reminder
/// into history, increments `continuation_count`, and returns `true` to continue.
pub(crate) async fn continue_after_stop(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    last_assistant_text: &str,
    stop_reason: &str,
    continuation_count: &mut u32,
    cancel: &tokio_util::sync::CancellationToken,
) -> bool {
    let Some(prompt) = run_stop_hook(
        session,
        agent,
        last_assistant_text,
        stop_reason,
        *continuation_count,
    )
    .await
    else {
        return false;
    };
    if cancel.is_cancelled() {
        return false;
    }
    let next = continuation_count.saturating_add(1);
    let mut message = pled_harness_types::Message::new(
        pled_harness_types::Role::User,
        vec![pled_harness_types::ContentBlock::Text {
            text: format!("<system-reminder>{prompt}</system-reminder>"),
        }],
    );
    message.meta.kind = pled_harness_types::MessageKind::SystemReminder;
    if let Err(error) = crate::turn::persist_history_message(session, agent, message).await {
        log::warn!(
            "stop hook continuation not delivered: session={} agent={}: {error}",
            session.id,
            agent.id()
        );
        return false;
    }
    *continuation_count = next;
    session.emit_notice(
        agent,
        ToastLevel::Info,
        format!("↻ stop hook requested continuation ({next}/{MAX_STOP_CONTINUATIONS})"),
    );
    true
}

async fn eval_user_prompt_submit(
    rules: &[HookRule],
    ctx: &HookCtx,
) -> (UserPromptDecision, Vec<String>) {
    let (mut warnings, mut injected) = (Vec::new(), Vec::new());
    for rule in matching(rules, None, None) {
        let outcome = run_rule(rule, ctx).await;
        match &outcome {
            HookRun::Exited {
                code: 0, stdout, ..
            } if !stdout.is_empty() => injected.push(stdout.clone()),
            HookRun::Exited { code: 0, .. } => {}
            HookRun::Exited {
                code: 2, stderr, ..
            } => {
                return (
                    UserPromptDecision::Block(block_reason(
                        USER_PROMPT_SUBMIT,
                        &rule.command,
                        stderr,
                        "submission",
                    )),
                    warnings,
                );
            }
            _ => {
                if let Some(text) = describe_outcome(USER_PROMPT_SUBMIT, &rule.command, &outcome) {
                    warnings.push(format!("{text}; prompt allowed"));
                }
            }
        }
    }
    let context = (!injected.is_empty())
        .then(|| pled_harness_types::truncate_head_tail(&injected.join("\n\n"), STDOUT_CAP));
    (UserPromptDecision::Allow { context }, warnings)
}

/// Run `user_prompt_submit` hooks BEFORE acquiring `submit_lock`.
pub async fn user_prompt_submit(session: &Arc<Session>, prompt: &str) -> UserPromptDecision {
    let rules = &session.config.hooks.user_prompt_submit;
    if rules.is_empty() {
        return UserPromptDecision::Allow { context: None };
    }
    let mut extra = serde_json::Map::new();
    extra.insert("prompt".into(), serde_json::json!(prompt));
    let ctx = extra_ctx(USER_PROMPT_SUBMIT, session, extra);
    let (decision, warnings) = eval_user_prompt_submit(rules, &ctx).await;
    if !warnings.is_empty() {
        let main = session.main_agent();
        for text in warnings {
            match &main {
                Some(agent) => warn_notice(session, agent, text),
                None => log::warn!("{text}"),
            }
        }
    }
    decision
}

async fn eval_pre_compact(
    rules: &[HookRule],
    ctx: &HookCtx,
    is_overflow: bool,
) -> (PreCompactDecision, Vec<String>) {
    let (mut warnings, mut pinned) = (Vec::new(), Vec::new());
    for rule in matching(rules, None, None) {
        let outcome = run_rule(rule, ctx).await;
        match &outcome {
            HookRun::Exited {
                code: 0, stdout, ..
            } if !stdout.is_empty() => pinned.push(stdout.clone()),
            HookRun::Exited { code: 0, .. } => {}
            HookRun::Exited {
                code: 2, stderr, ..
            } if is_overflow => {
                let detail = if stderr.is_empty() {
                    String::new()
                } else {
                    format!(": {stderr}")
                };
                warnings.push(format!(
                    "{PRE_COMPACT} hook `{}` returned exit 2 during overflow compaction{detail}; ignoring block to avoid wedging session",
                    rule.command
                ));
            }
            HookRun::Exited {
                code: 2, stderr, ..
            } => {
                return (
                    PreCompactDecision::Block(block_reason(
                        PRE_COMPACT,
                        &rule.command,
                        stderr,
                        "compaction",
                    )),
                    warnings,
                );
            }
            _ => {
                if let Some(text) = describe_outcome(PRE_COMPACT, &rule.command, &outcome) {
                    warnings.push(format!("{text}; compaction allowed"));
                }
            }
        }
    }
    (PreCompactDecision::Proceed { pinned }, warnings)
}

/// Run `pre_compact` hooks before compaction.
/// Never blocks when `is_overflow` is `true` (overflow recovery must proceed).
pub async fn pre_compact(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    trigger: &str,
    is_overflow: bool,
) -> PreCompactDecision {
    let rules = &session.config.hooks.pre_compact;
    if rules.is_empty() {
        return PreCompactDecision::Proceed { pinned: Vec::new() };
    }
    let mut extra = serde_json::Map::new();
    extra.insert("agent_id".into(), serde_json::json!(agent.id().as_str()));
    extra.insert("trigger".into(), serde_json::json!(trigger));
    extra.insert("is_overflow".into(), serde_json::json!(is_overflow));
    let ctx = extra_ctx(PRE_COMPACT, session, extra);
    let serial = agent.hook_lock.lock().await;
    let (decision, warnings) = eval_pre_compact(rules, &ctx, is_overflow).await;
    drop(serial);
    for text in warnings {
        warn_notice(session, agent, text);
    }
    decision
}

/// Fire `subagent_stop` hooks when a subagent completes or stops.
pub fn subagent_stop(session: &Arc<Session>, agent: &Arc<Agent>, stop_reason: &str) {
    if session.config.hooks.subagent_stop.is_empty() {
        return;
    }
    let info = agent.info();
    let mut extra = serde_json::Map::new();
    extra.insert("agent_id".into(), serde_json::json!(info.id.as_str()));
    extra.insert("agent_name".into(), serde_json::json!(info.name));
    extra.insert("stop_reason".into(), serde_json::json!(stop_reason));
    if let Some(summary) = info.summary {
        extra.insert(
            "summary".into(),
            serde_json::json!(pled_harness_types::truncate_head_tail(&summary, STDOUT_CAP)),
        );
    }
    if let Some(error) = info.error {
        extra.insert(
            "error".into(),
            serde_json::json!(pled_harness_types::truncate_head_tail(&error, STDERR_CAP)),
        );
    }
    let ctx = extra_ctx(SUBAGENT_STOP, session, extra);
    fire_detached(
        session,
        Some(agent),
        &session.config.hooks.subagent_stop,
        ctx,
    );
}

#[cfg(test)]
#[path = "hooks_tests.rs"]
mod hooks_tests;
