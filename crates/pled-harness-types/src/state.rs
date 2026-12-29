//! Session state DTOs shared by daemon, store and clients: mode, agents, plan,
//! background tasks, usage, permissions.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ids::SessionId;
use crate::model::{AutoEffortMode, Effort, ModelRoute};

mod agent;
mod limits;
mod permission;
mod plan;
mod task;
mod usage;

pub use agent::*;
pub use limits::*;
pub use permission::*;
pub use plan::*;
pub use task::*;
pub use usage::*;

/// The single permission/behaviour axis, cycled with `shift+tab`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Ask before edits and non-trivial commands.
    #[default]
    Build,
    /// Auto-accept edits and low-risk commands; ask only for `Confirm` risk.
    Auto,
    /// Read-only tools, read-only `bash`, the network tools and the plan tool.
    Plan,
    /// No prompts except the catastrophic deny.
    Bypass,
}

impl Mode {
    pub const CYCLE: [Mode; 4] = [Mode::Build, Mode::Auto, Mode::Plan, Mode::Bypass];

    pub fn next(self) -> Mode {
        match self {
            Mode::Build => Mode::Auto,
            Mode::Auto => Mode::Plan,
            Mode::Plan => Mode::Bypass,
            Mode::Bypass => Mode::Build,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Build => "build",
            Mode::Auto => "auto",
            Mode::Plan => "plan",
            Mode::Bypass => "bypass",
        }
    }

    pub fn parse(s: &str) -> Option<Mode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "build" => Some(Mode::Build),
            "auto" => Some(Mode::Auto),
            "plan" => Some(Mode::Plan),
            "bypass" => Some(Mode::Bypass),
            _ => None,
        }
    }

    /// Footer row-1 label.
    pub fn label(self) -> &'static str {
        match self {
            Mode::Build => "Build",
            Mode::Auto => "Auto",
            Mode::Plan => "Plan",
            Mode::Bypass => "Bypass",
        }
    }

    /// Footer row-2 description.
    pub fn permission_line(self) -> &'static str {
        match self {
            Mode::Build => "ask before edits and commands",
            Mode::Auto => "auto-accept edits and safe commands",
            Mode::Plan => "read-only, plan mode",
            Mode::Bypass => "bypass permissions on",
        }
    }
}

fn is_auto_effort_off(mode: &AutoEffortMode) -> bool {
    mode.is_off()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionMeta {
    pub id: SessionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub cwd: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_branch: Option<String>,
    /// Whether the worktree has uncommitted changes to tracked files (`git
    /// status --porcelain=v1 -uno`). Live state, never persisted: the daemon
    /// fills it on attach and after a turn that wrote files or ran commands;
    /// `None` outside a repo, without git, or before the first check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_dirty: Option<bool>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub model: ModelRoute,
    pub effort: Effort,
    /// Automatic reasoning effort mode (`off` | `decider` | `self_tool`), active only on cache-safe models.
    #[serde(default, skip_serializing_if = "is_auto_effort_off")]
    pub auto_effort: AutoEffortMode,
    pub mode: Mode,
    /// First user prompt, used as the title before the model names the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_prompt: Option<String>,
    /// Zero-data-retention session toggle (`zdr = "session"`): blocks network
    /// tools, MCP calls and subagent spawns, and restricts model switching to
    /// routes flagged `zdr_capable`.
    #[serde(default)]
    pub zdr: bool,
    /// Pinned to the top of the session list (`PinSession`). Kept in the store beside the
    /// session, not in its live state: only list replies carry the current value.
    #[serde(default)]
    pub pinned: bool,
    /// Devin Fusion: the lead and the sidekick, when the session runs in it. The
    /// session's `model` is then the lead's route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fusion: Option<crate::fusion::FusionPick>,
    /// Parent session this session was cloned from (`CloneSession`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_session: Option<SessionId>,
    /// Main-agent transcript item seq in `parent_session` at which this session branched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branched_from_seq: Option<u64>,
    /// Canonical paths of the files (never folders) the user attached to this session and the
    /// daemon admitted with a message: the main agent's read-only tools do not raise the
    /// secret-file prompt for exactly these. The daemon's own state — stored with the session
    /// (`meta_json`), never sent to a client.
    #[serde(skip)]
    pub attached: Vec<String>,
}

/// Attached files a session keeps; past it the oldest are forgotten.
pub const MAX_ATTACHED_PATHS: usize = 256;

impl SessionMeta {
    /// A session header with everything optional left empty: no name, branch,
    /// git state or first prompt, zero timestamps, default effort and mode,
    /// ZDR off. Fixtures override what they care about with `..new(..)`.
    pub fn new(id: SessionId, cwd: PathBuf, model: ModelRoute) -> Self {
        Self {
            id,
            name: None,
            cwd,
            git_branch: None,
            git_dirty: None,
            created_at_ms: 0,
            updated_at_ms: 0,
            model,
            effort: Effort::default(),
            auto_effort: AutoEffortMode::Off,
            mode: Mode::default(),
            first_prompt: None,
            zdr: false,
            pinned: false,
            fusion: None,
            parent_session: None,
            branched_from_seq: None,
            attached: Vec::new(),
        }
    }

    /// Title for the rail header: model-generated name, else first words of the prompt.
    pub fn title(&self) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        match &self.first_prompt {
            Some(prompt) => {
                let words: Vec<&str> = prompt.split_whitespace().take(6).collect();
                let mut title = words.join(" ");
                if title.chars().count() > 40 {
                    title = format!("{}…", truncate_chars(&title, 39));
                }
                title
            }
            None => "new session".to_string(),
        }
    }

    /// Whether the session header is within the caps of the session DTOs.
    pub fn validate(&self) -> Result<(), LimitError> {
        check_chars("session id", self.id.as_str(), ID_MAX_CHARS)?;
        check_chars(
            "session name",
            self.name.as_deref().unwrap_or(""),
            NAME_MAX_CHARS,
        )?;
        check_bytes("session cwd", &self.cwd.to_string_lossy(), PATH_MAX_BYTES)?;
        check_chars(
            "session git branch",
            self.git_branch.as_deref().unwrap_or(""),
            TITLE_MAX_CHARS,
        )?;
        check_chars(
            "session first prompt",
            self.first_prompt.as_deref().unwrap_or(""),
            TEXT_MAX_CHARS,
        )?;
        if let Some(fusion) = &self.fusion {
            check_route(&fusion.lead)?;
            check_route(&fusion.sidekick)?;
        }
        if let Some(parent) = &self.parent_session {
            check_chars("parent session id", parent.as_str(), ID_MAX_CHARS)?;
        }
        check_route(&self.model)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToastLevel {
    Info,
    Success,
    Warn,
    Error,
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod state_tests;
