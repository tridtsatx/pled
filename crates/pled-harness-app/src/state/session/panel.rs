//! Detail-panel targets and ownership of transcript, log, and diff content.

use pled_harness_types::{AgentId, TaskId};

use crate::state::transcript::{Transcript, TranscriptRender};

/// What the detail side-panel is showing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelTarget {
    Agent(AgentId),
    Task(TaskId),
    /// An MCP server's daemon-log tail — the menu's `l` action (§5.3). The
    /// lines are read locally off `paths.daemon_log()`; there is no daemon
    /// request behind this target, so `Action::LoadPanel` skips it.
    McpServer(String),
    /// The Files level's `enter` (§5.5): the worktree diff of one touched
    /// file. The patch is produced by a deferred `git` job
    /// (`files.diff_want` → `BgResponse::FileDiffReady` → [`PanelDiff`]) —
    /// there is no daemon request, so `Action::LoadPanel` skips it.
    FileDiff {
        path: String,
    },
    /// The Git level's `enter` (§5.10): one commit's patch. `Request::GitDiff`
    /// flies the moment the row opens (not via `LoadPanel`); the reply lands
    /// in `state.git.diff`, keyed by hash.
    CommitDiff {
        hash: String,
    },
}

pub struct PanelState<T: TranscriptRender = (), D = ()> {
    pub target: Option<PanelTarget>,
    /// The agent whose items `agent_transcript` holds. The panel follows the
    /// focus, and focus moves on its own: a stream for one agent is written into
    /// this buffer while the header already names the next one, so the buffer
    /// carries the agent it belongs to and the paint path drops a mismatch
    /// rather than showing one agent's answer under another's name.
    agent_owner: Option<AgentId>,
    pub agent_transcript: Transcript<T>,
    /// The target whose output `task_lines` holds — the same ownership question
    /// for the log-shaped panels (a task's spool output, an MCP server's log).
    lines_owner: Option<PanelTarget>,
    pub task_lines: Vec<String>,
    pub task_total_lines: u64,
    pub scroll: usize,
    pub diff: Option<PanelDiff<D>>,
}

impl<T: TranscriptRender, D> PanelState<T, D> {
    pub fn new(transcript_cells: usize) -> Self {
        Self {
            target: None,
            agent_owner: None,
            agent_transcript: Transcript::new(transcript_cells),
            lines_owner: None,
            task_lines: Vec::new(),
            task_total_lines: 0,
            scroll: 0,
            diff: None,
        }
    }

    /// The agent transcript to paint for `agent`, emptied first when the panel
    /// has moved to another agent.
    pub fn agent_transcript_for(&mut self, agent: &AgentId) -> &mut Transcript<T> {
        if self
            .agent_owner
            .as_ref()
            .is_some_and(|owner| owner != agent)
        {
            self.agent_transcript.reset(Vec::new(), false);
        }
        self.agent_owner = Some(agent.clone());
        &mut self.agent_transcript
    }

    /// Forget the agent transcript and whose it was: the agents it came from
    /// are gone (a cleared context), whatever the panel shows now.
    pub fn drop_agent_transcript(&mut self) {
        self.agent_transcript.reset(Vec::new(), false);
        self.agent_owner = None;
    }

    /// The agent transcript, but only while it belongs to `agent`.
    pub fn owned_agent_transcript(&self, agent: &AgentId) -> Option<&Transcript<T>> {
        (self.agent_owner.as_ref() == Some(agent)).then_some(&self.agent_transcript)
    }

    /// The spool/log lines to paint for `target`, emptied first when the panel
    /// has moved to another target.
    pub fn lines_for(&mut self, target: &PanelTarget) -> &[String] {
        if self
            .lines_owner
            .as_ref()
            .is_some_and(|owner| owner != target)
        {
            self.task_lines.clear();
            self.task_total_lines = 0;
        }
        self.lines_owner = Some(target.clone());
        &self.task_lines
    }

    /// The spool/log lines, but only while they belong to `target`.
    pub fn owned_lines(&self, target: &PanelTarget) -> Option<&[String]> {
        (self.lines_owner.as_ref() == Some(target)).then_some(&self.task_lines[..])
    }
}

impl<T: TranscriptRender, D> Default for PanelState<T, D> {
    fn default() -> Self {
        Self::new(300)
    }
}

pub struct PanelDiff<D = ()> {
    pub path: String,
    pub patch: Option<String>,
    pub status: Option<crate::state::files::FileStatus>,
    pub truncated: bool,
    pub note: Option<String>,
    /// Frontend-owned rendered diff cache.
    pub rendered: Option<D>,
}
