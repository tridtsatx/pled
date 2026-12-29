//! Per-call context and host-facing permission, agent, task, and ledger data.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pled_harness_exec::TaskSpec;
use pled_harness_types::{
    AgentId, CallId, Effort, Mode, ModelRoute, PermissionDecision, RiskLevel, SessionId, TaskId,
    TaskInfo,
};
use tokio_util::sync::CancellationToken;

use super::ToolHost;
use crate::output::ToolError;

/// Per-call context handed to [`crate::Tool::call`].
#[derive(Clone)]
pub struct ToolCtx {
    pub session: SessionId,
    pub agent: AgentId,
    pub agent_name: String,
    pub call_id: CallId,
    pub cwd: PathBuf,
    pub mode: Mode,
    pub host: Arc<dyn ToolHost>,
    pub cancel: CancellationToken,
    /// From `[context].tool_output_cap_chars`.
    pub output_cap_chars: usize,
    /// From `[exec].yield_after_secs`: foreground wait before a command is backgrounded.
    pub exec_yield_after: Duration,
    /// From `[exec].default_timeout_secs`.
    pub exec_default_timeout: Duration,
    /// Explicit tool name when called through the runtime.
    pub tool_name: Option<String>,
    /// Explicit tool kind when called through the runtime.
    pub tool_kind: Option<crate::ToolKind>,
    /// Snapshot of the agent's registry for this call — `batch` resolves its
    /// ops through it, so a disabled or unavailable tool fails inside a batch
    /// exactly as it would standalone.
    pub tools: crate::registry::ToolRegistry,
}

impl ToolCtx {
    /// Whether the caller can change a file by hashline anchors: it has `edit` and is not
    /// in Plan mode. `read` adds anchors by default only then: they cost ~3 tokens a line
    /// that a read-only caller (a Plan-mode agent, an `explore` subagent) never uses. An
    /// empty registry is a call outside any agent's tool set, with nothing to judge by:
    /// anchors stay. (`multi_edit`, hidden from the model, is not a reason to anchor.)
    pub fn edits_by_anchor(&self) -> bool {
        self.mode != Mode::Plan && (self.tools.is_empty() || self.tools.get("edit").is_some())
    }

    /// Attach explicit tool identity to this context.
    pub fn with_tool(mut self, name: impl Into<String>, kind: crate::ToolKind) -> Self {
        self.tool_name = Some(name.into());
        self.tool_kind = Some(kind);
        self
    }
    /// Resolve a model-supplied path against the working directory. On Windows a
    /// MSYS `/c/...` path is a drive path, not a path on the current drive.
    pub fn resolve(&self, path: &Path) -> PathBuf {
        if cfg!(windows) {
            pled_harness_types::resolve_model_path(&self.cwd, &path.to_string_lossy(), true)
        } else {
            // Not through the `&str` form: a non-UTF-8 Unix path must stay intact.
            self.cwd.join(path)
        }
    }

    /// Ask for permission with a one-line title and a detail block. Returns `Err(Denied)`
    /// when refused, so tools can `?` it.
    pub async fn require_permission(
        &self,
        title: impl Into<String>,
        detail: impl Into<String>,
        risk: Option<RiskLevel>,
    ) -> Result<PermissionDecision, ToolError> {
        self.require_permission_on(None, title, detail, risk).await
    }

    /// [`Self::require_permission`] for a call about `subject` (the command it
    /// runs, the files it writes): what persistent permission rules match.
    pub async fn require_permission_on(
        &self,
        subject: Option<PermissionSubject>,
        title: impl Into<String>,
        detail: impl Into<String>,
        risk: Option<RiskLevel>,
    ) -> Result<PermissionDecision, ToolError> {
        self.host
            .request_permission(PermissionDraft {
                agent: self.agent.clone(),
                agent_name: self.agent_name.clone(),
                call_id: self.call_id.clone(),
                title: title.into(),
                detail: detail.into(),
                risk,
                tool_name: self.tool_name.clone(),
                tool_kind: self.tool_kind,
                subject,
                user_attached: false,
            })
            .await
            .into_result("user denied the request")
    }
}

/// The host's answer to a permission request. `reason` explains a `Deny` that
/// was NOT the user's refusal: the policy gate's reason, `zdr_blocked: …`,
/// `interrupted`, or a client-supplied note. `None` on `Deny` means the user
/// pressed deny without a comment.
#[derive(Clone, Debug, PartialEq)]
pub struct PermissionOutcome {
    pub decision: PermissionDecision,
    pub reason: Option<String>,
}

impl PermissionOutcome {
    /// `Ok(decision)` for `Allow*`; `Err(ToolError::Denied)` for `Deny`.
    /// `user_denied` is the model-facing text for a bare user refusal; a
    /// `Some` reason is quoted back verbatim and marked as an automatic deny
    /// so the model does not retry the same call expecting a user answer.
    pub fn into_result(self, user_denied: &str) -> Result<PermissionDecision, ToolError> {
        match self.decision {
            PermissionDecision::AllowOnce
            | PermissionDecision::AllowSession
            | PermissionDecision::AllowProject => Ok(self.decision),
            PermissionDecision::Deny => {
                let message = match self.reason {
                    Some(reason) => {
                        let reason = reason.trim().trim_end_matches('.');
                        format!(
                            "{reason}. This call was denied automatically, not refused by the \
                             user — do not retry it; choose a different approach or ask the user."
                        )
                    }
                    None => user_denied.to_string(),
                };
                Err(ToolError::Denied(message))
            }
        }
    }
}

impl From<PermissionDecision> for PermissionOutcome {
    fn from(decision: PermissionDecision) -> Self {
        Self {
            decision,
            reason: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PermissionDraft {
    pub agent: AgentId,
    pub agent_name: String,
    pub call_id: CallId,
    pub title: String,
    pub detail: String,
    pub risk: Option<RiskLevel>,
    pub tool_name: Option<String>,
    pub tool_kind: Option<crate::ToolKind>,
    /// What the call acts on, for `[permissions]` allow/deny rules and project
    /// grants. `None`: only tool-name rules apply.
    pub subject: Option<PermissionSubject>,
    /// The call reads a file the user attached to the conversation (a secret-file read the
    /// user already agreed to by attaching it). It only turns the prompt into an allow: deny
    /// rules, Plan mode and the other hard gates decide first and still win.
    pub user_attached: bool,
}

/// The resource a permission request is about, as the tool knows it — never
/// re-parsed from the prompt's title or detail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PermissionSubject {
    /// Shell command lines, verbatim: one for `bash`, one per op for `batch`.
    Commands(Vec<String>),
    /// Absolute paths (as resolved against the tool's cwd) of the files the
    /// call writes.
    Paths(Vec<PathBuf>),
}

impl PermissionDraft {
    pub fn new(
        agent: AgentId,
        agent_name: impl Into<String>,
        call_id: CallId,
        title: impl Into<String>,
        detail: impl Into<String>,
        risk: Option<RiskLevel>,
    ) -> Self {
        Self {
            agent,
            agent_name: agent_name.into(),
            call_id,
            title: title.into(),
            detail: detail.into(),
            risk,
            tool_name: None,
            tool_kind: None,
            subject: None,
            user_attached: false,
        }
    }

    /// Marks the call as a read of a file the user attached (see [`Self::user_attached`]).
    pub fn with_user_attached(mut self) -> Self {
        self.user_attached = true;
        self
    }

    pub fn with_subject(mut self, subject: PermissionSubject) -> Self {
        self.subject = Some(subject);
        self
    }

    pub fn with_tool(mut self, name: impl Into<String>, kind: crate::ToolKind) -> Self {
        self.tool_name = Some(name.into());
        self.tool_kind = Some(kind);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AgentSpec {
    pub prompt: String,
    pub name: Option<String>,
    pub model: Option<ModelRoute>,
    pub effort: Option<Effort>,
    /// `true` = copy of the parent's history at spawn time.
    pub fork: bool,
    /// Tool names allowed for the subagent; `None` = the default subagent set,
    /// which is the orchestrator's own set. Purely a narrowing: naming a tool
    /// that does not exist is ignored, never an error.
    pub tools: Option<Vec<String>>,
    /// Tool names to drop, applied after [`Self::tools`]. This is how an
    /// orchestrator trims a subagent without restating the tools it wants: a
    /// subagent that edits files gains nothing from every browser schema in
    /// the set, and at 128 subagents those schemas are sent on every step.
    /// Exclude wins where both lists name the same tool.
    pub exclude_tools: Option<Vec<String>>,
}

/// What `agent send` did with the message — the tool output names it, so the
/// orchestrator knows whether the subagent is reading it now or starting over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendOutcome {
    /// The subagent is mid-turn and reads the message at its next step.
    Delivered,
    /// The subagent was blocked in `ask_parent`: the message is its answer.
    Answered,
    /// The subagent had ended (finished or stopped): the message started a
    /// new turn on its retained context. `previous_report` is the report it
    /// ended with when the orchestrator had not read it yet — handed back here
    /// so it cannot arrive after the resume, posing as the reply.
    Resumed { previous_report: Option<String> },
}

impl SendOutcome {
    /// What the message did to agent `id`, as the orchestrator reads it — in
    /// the call's result, or after the fact when the call was interrupted.
    pub fn describe(&self, id: &AgentId) -> String {
        match self {
            Self::Delivered => {
                format!("Message delivered to agent {id}; it reads it at its next step.")
            }
            Self::Answered => {
                format!("Agent {id} was waiting on its question; your message answered it.")
            }
            Self::Resumed { previous_report } => {
                let mut text = format!(
                    "Agent {id} had ended; your message resumed it with its context. \
                     Its next report arrives as <agent_finished>."
                );
                if let Some(report) = previous_report {
                    text.push_str(&format!(
                        "\n\nIt had finished with this report, which you had not read \
                         yet:\n{report}"
                    ));
                }
                text
            }
        }
    }

    /// The short word the call's transcript row shows.
    pub fn preview(&self) -> &'static str {
        match self {
            Self::Delivered => "delivered",
            Self::Answered => "answered",
            Self::Resumed { .. } => "resumed",
        }
    }
}

/// A subagent the user stopped. The orchestrator resumes it only with the
/// user's say-so: `stop` names this stop, and leave given for it does not
/// carry over to a stop made after the user was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserStop {
    pub name: String,
    pub stop: u64,
}

/// How an `ask_parent` question ended, when it did not end in a stop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParentReply {
    /// The orchestrator's `agent send`, capped.
    Answered(String),
    /// The orchestrator completed a turn that showed it the question without
    /// answering.
    Unanswered,
    /// The orchestrator's turn failed after it was shown the question, or the
    /// question could not be delivered at all.
    ParentFailed,
    /// Too many questions in a row went unanswered: this one was not sent.
    NotAnswering,
}

/// Parameters passed from media tools to [`ToolHost::generate_media`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolMediaRequest {
    pub kind: pled_harness_types::media::MediaKind,
    pub prompt: String,
    pub model: Option<String>,
    pub size: Option<String>,
    pub aspect_ratio: Option<String>,
    pub duration_secs: Option<u32>,
    pub count: Option<u32>,
    pub reference_images: Vec<String>,
    pub output_path: Option<String>,
}

/// Borrow mode requested by a tool against the session's file ledger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorrowMode {
    /// Shared read borrow (`&`): compatible with other shared borrows and disjoint scopes.
    Shared,
    /// Exclusive write borrow (`&mut`): conflicts with overlapping borrows from other agents.
    Exclusive,
}

/// Compact delta returned by [`ToolHost::ledger_delta_read`] when a file changed
/// slightly since the agent's last clean full read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeltaRead {
    pub old_short: String,
    pub new_short: String,
    pub total_lines: usize,
    pub old_line_count: usize,
    pub changed_lines: usize,
    /// 0-based, sorted, non-overlapping line ranges (including context) to render.
    pub ranges: Vec<std::ops::Range<usize>>,
    /// Estimated tokens saved versus sending the full file again.
    pub saved_tokens: u64,
}

/// What kind of change a tool is about to make, passed to [`ToolHost::ledger_check`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteIntent {
    /// `write`: the whole file is replaced.
    Write,
    /// `edit`/`multi_edit` exact-string replacement.
    Edit,
    /// `edit`/`multi_edit` hashline ops (anchors already verified by the applier).
    Hashline,
    /// `edit` with `files`: an exact or regex replace computed on the file's current
    /// text under the ledger lock, every change shown to the user in one diff. What
    /// the agent has seen does not matter to it: the ledger lets it through whether
    /// the file is unread or changed since the read (with a note saying so) and
    /// records the write as for any other intent.
    Replace,
}

/// A write the file ledger let through. `note` (when set) tells the model what other
/// agents changed since its read on lines this write did not touch; tools append it
/// to their output.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LedgerPass {
    pub note: Option<String>,
}

/// Held while a tool reads, checks and writes paths ([`ToolHost::ledger_lock`]):
/// other writers of the same paths wait until it is dropped. Opaque so hosts can put
/// any guard inside.
#[must_use = "the paths are unlocked as soon as this is dropped"]
pub struct WriteLock {
    _held: Option<Box<dyn Send>>,
}

impl WriteLock {
    /// A lock that holds nothing (hosts without a ledger).
    pub fn unlocked() -> Self {
        Self { _held: None }
    }

    /// Keep `guard` alive until this lock is dropped.
    pub fn holding(guard: impl Send + 'static) -> Self {
        Self {
            _held: Some(Box::new(guard)),
        }
    }
}

/// Result of waiting on tasks.
#[derive(Clone, Debug, PartialEq)]
pub enum WaitOutcome {
    Finished,
    Timeout,
    Progress,
    Cancelled,
}

/// A task a tool call started.
#[derive(Debug)]
pub struct SpawnedTask {
    pub id: TaskId,
    /// Set for a foreground task (`!spec.background`): the call reports the
    /// task's end and holds this until its result is in hand
    /// ([`pled_harness_exec::ForegroundGuard::delivered`]); dropping it earlier — an
    /// interrupted call — hands the task over instead.
    pub foreground: Option<pled_harness_exec::ForegroundGuard>,
}

impl SpawnedTask {
    /// Start `spec` on `tasks`, with a guard when it runs in the foreground.
    pub async fn start(
        tasks: &pled_harness_exec::TaskManager,
        spec: TaskSpec,
    ) -> Result<(TaskInfo, Self), pled_harness_exec::ExecError> {
        if spec.background {
            let info = tasks.spawn(spec).await?;
            let id = info.id.clone();
            return Ok((
                info,
                Self {
                    id,
                    foreground: None,
                },
            ));
        }
        let (info, guard) = tasks.spawn_foreground(spec).await?;
        let id = info.id.clone();
        Ok((
            info,
            Self {
                id,
                foreground: Some(guard),
            },
        ))
    }
}

/// A hint of the `context` tool to the harness's context economy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextHint {
    /// Tool results (handles `c12` or ranges `c09-c14`) the model will not need again.
    Mark(Vec<String>),
    /// About this many more model calls finish the task.
    Remaining(u32),
    /// The history may be summarised when it pays off.
    Compact,
    /// A subtask just ended.
    Boundary,
}
