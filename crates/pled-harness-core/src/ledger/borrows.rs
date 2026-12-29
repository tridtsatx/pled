//! Per-agent file borrow ownership (`&` shared read / `&mut` exclusive write)
//! with optional glob patterns and tree-sitter symbol scopes resolved outside
//! every mutex via `pled_harness_outline` (see [`super::borrow_scope`]).
//!
//! Ownership & bounds:
//! - [`BorrowTable`] lives on [`super::FileLedger`] behind its own mutex,
//!   separate from `LedgerState`, so borrow guards never stall diffs or digests.
//! - Capped at [`MAX_BORROWS`] session-wide and [`MAX_BORROWS_PER_AGENT`] per
//!   agent; stale borrows are freed on `Drop` (for [`BorrowGuard`]),
//!   [`FileLedger::release_agent`], or [`FileLedger::clear`].

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use globset::GlobMatcher;
use pled_harness_tools::host::BorrowMode;
use pled_harness_types::AgentId;

use super::borrow_scope::{BorrowScope, compile_glob, path_matches_glob, resolve_borrow_scope};
use super::{FileLedger, fold_key, ledger_key};

/// Maximum active borrows held concurrently across one session.
pub const MAX_BORROWS: usize = 1024;
/// Maximum active borrows held concurrently by a single agent.
pub const MAX_BORROWS_PER_AGENT: usize = 128;

/// One active borrow held by an agent.
struct BorrowEntry {
    id: u64,
    agent: AgentId,
    agent_name: String,
    path: PathBuf,
    glob: Option<String>,
    matcher: Option<GlobMatcher>,
    mode: BorrowMode,
    scope: BorrowScope,
    #[allow(dead_code)]
    tick: u64,
}

impl BorrowEntry {
    fn mode_label(&self) -> &'static str {
        match self.mode {
            BorrowMode::Shared => "& read",
            BorrowMode::Exclusive => "&mut write",
        }
    }

    fn matches_target(
        &self,
        path: &Path,
        glob: Option<&str>,
        matcher: Option<&GlobMatcher>,
    ) -> bool {
        if self.path == path {
            return true;
        }
        if let (Some(a), Some(b)) = (self.glob.as_deref(), glob)
            && a == b
        {
            return true;
        }
        if let Some(m) = &self.matcher
            && path_matches_glob(m, self.glob.as_deref(), path)
        {
            return true;
        }
        if let Some(m) = matcher
            && path_matches_glob(m, glob, &self.path)
        {
            return true;
        }
        false
    }

    fn conflicts_with(
        &self,
        agent: &AgentId,
        path: &Path,
        mode: BorrowMode,
        glob: Option<&str>,
        matcher: Option<&GlobMatcher>,
        scope: &BorrowScope,
    ) -> bool {
        if &self.agent == agent {
            return false;
        }
        if self.mode == BorrowMode::Shared && mode == BorrowMode::Shared {
            return false;
        }
        if !self.matches_target(path, glob, matcher) {
            return false;
        }
        self.scope.overlaps(scope)
    }
}

/// Session-wide bounded table of active file borrows.
#[derive(Default)]
pub(super) struct BorrowTable {
    entries: Vec<BorrowEntry>,
    next_id: u64,
    tick: u64,
}

impl BorrowTable {
    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.next_id = 0;
        self.tick = 0;
    }

    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn release_agent(&mut self, agent: &AgentId) -> usize {
        let before = self.entries.len();
        self.entries.retain(|e| &e.agent != agent);
        before - self.entries.len()
    }

    pub(super) fn release_path(&mut self, agent: &AgentId, path: &Path) -> bool {
        let before = self.entries.len();
        self.entries
            .retain(|e| !(&e.agent == agent && e.path == path));
        self.entries.len() < before
    }

    fn release_id(&mut self, id: u64) {
        self.entries.retain(|e| e.id != id);
    }

    fn find_conflict(
        &self,
        agent: &AgentId,
        path: &Path,
        mode: BorrowMode,
        glob: Option<&str>,
        matcher: Option<&GlobMatcher>,
        scope: &BorrowScope,
    ) -> Option<&BorrowEntry> {
        self.entries
            .iter()
            .find(|e| e.conflicts_with(agent, path, mode, glob, matcher, scope))
    }

    fn has_other_on_target(
        &self,
        agent: &AgentId,
        path: &Path,
        glob: Option<&str>,
        matcher: Option<&GlobMatcher>,
    ) -> bool {
        self.entries
            .iter()
            .any(|e| &e.agent != agent && e.matches_target(path, glob, matcher))
    }

    #[allow(clippy::too_many_arguments)]
    fn try_insert(
        &mut self,
        agent: &AgentId,
        agent_name: &str,
        path: PathBuf,
        shown: &str,
        mode: BorrowMode,
        glob: Option<&str>,
        matcher: Option<GlobMatcher>,
        scope: BorrowScope,
    ) -> Result<(u64, bool), String> {
        if let Some(holder) = self.find_conflict(agent, &path, mode, glob, matcher.as_ref(), &scope)
        {
            return Err(format_conflict(shown, holder, mode, glob, &scope));
        }
        let per_agent = self.entries.iter().filter(|e| &e.agent == agent).count();
        if per_agent >= MAX_BORROWS_PER_AGENT {
            return Err(format!(
                "agent {agent_name} already holds {MAX_BORROWS_PER_AGENT} active file borrows; \
                 release finished borrows before acquiring {shown}"
            ));
        }
        if self.entries.len() >= MAX_BORROWS {
            return Err(format!(
                "session borrow table reached its cap of {MAX_BORROWS} active borrows; \
                 retry after another agent finishes"
            ));
        }
        let disjoint = self.has_other_on_target(agent, &path, glob, matcher.as_ref());
        self.next_id = self.next_id.saturating_add(1);
        self.tick = self.tick.saturating_add(1);
        let id = self.next_id;
        self.entries.push(BorrowEntry {
            id,
            agent: agent.clone(),
            agent_name: agent_name.to_string(),
            path,
            glob: glob.map(str::to_string),
            matcher,
            mode,
            scope,
            tick: self.tick,
        });
        Ok((id, disjoint))
    }
}

/// RAII handle that releases one ephemeral borrow when dropped.
#[must_use = "the file borrow is released as soon as this guard is dropped"]
pub struct BorrowGuard {
    id: u64,
    borrows: Arc<Mutex<BorrowTable>>,
}

impl Drop for BorrowGuard {
    fn drop(&mut self) {
        let mut table = self.borrows.lock().unwrap_or_else(|p| p.into_inner());
        table.release_id(self.id);
    }
}

fn format_conflict(
    shown: &str,
    holder: &BorrowEntry,
    requested_mode: BorrowMode,
    requested_glob: Option<&str>,
    requested_scope: &BorrowScope,
) -> String {
    let req_label = match requested_mode {
        BorrowMode::Shared => "& read",
        BorrowMode::Exclusive => "&mut write",
    };
    let holder_target = match &holder.glob {
        Some(g) => format!("glob `{g}`"),
        None => holder.path.to_string_lossy().into_owned(),
    };
    let req_target = match requested_glob {
        Some(g) => format!("{shown} (glob `{g}`)"),
        None => shown.to_string(),
    };
    format!(
        "borrow conflict on {req_target}: agent {} holds {} on {holder_target} ({}), \
         overlapping your {req_label} request ({}). Retry after agent {} finishes, \
         or narrow your edit to a disjoint symbol/line range.",
        holder.agent_name,
        holder.mode_label(),
        holder.scope.describe(),
        requested_scope.describe(),
        holder.agent_name
    )
}

impl FileLedger {
    /// Number of active borrows right now.
    pub fn borrow_count(&self) -> usize {
        self.borrows.lock().map(|b| b.len()).unwrap_or(0)
    }

    /// Check whether `agent` conflicts with any active borrow held by another agent
    /// (called inside `check` before drift validation).
    pub(super) fn check_active_borrows(
        &self,
        agent: &AgentId,
        key: &Path,
        shown: &str,
        mode: BorrowMode,
        scope: &BorrowScope,
    ) -> Result<bool, String> {
        let table = self.borrows.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(holder) = table.find_conflict(agent, key, mode, None, None, scope) {
            self.conflict_retries.fetch_add(1, Ordering::Relaxed);
            return Err(format_conflict(shown, holder, mode, None, scope));
        }
        // Skip bumping disjointness if `agent` already holds a borrow on this target
        // (its `borrow_guard`/`acquire_borrow` call already counted it).
        let already_held = table
            .entries
            .iter()
            .any(|e| &e.agent == agent && e.path == key);
        Ok(!already_held && table.has_other_on_target(agent, key, None, None))
    }

    /// Acquire a persistent borrow (released via [`Self::release_path`],
    /// [`Self::release_agent`], or [`Self::clear`]). Outline parsing and line
    /// diffing always execute outside every mutex.
    #[allow(clippy::too_many_arguments)]
    pub async fn acquire_borrow(
        &self,
        agent: &AgentId,
        agent_name: &str,
        path: &Path,
        shown: &str,
        mode: BorrowMode,
        glob: Option<&str>,
        symbol: Option<&str>,
        current: Option<&str>,
        proposed: Option<&str>,
    ) -> Result<(), String> {
        let key = ledger_key(path).await;
        let matcher = compile_glob(glob)?;
        let scope = resolve_borrow_scope(&key, symbol, current, proposed).await;
        let res = {
            let mut table = self.borrows.lock().unwrap_or_else(|p| p.into_inner());
            table.try_insert(agent, agent_name, key, shown, mode, glob, matcher, scope)
        };
        match res {
            Ok((_, disjoint)) => {
                if disjoint {
                    self.disjoint_passes.fetch_add(1, Ordering::Relaxed);
                }
                Ok(())
            }
            Err(msg) => {
                self.conflict_retries.fetch_add(1, Ordering::Relaxed);
                Err(msg)
            }
        }
    }

    /// Acquire an ephemeral RAII borrow released automatically when the returned
    /// [`BorrowGuard`] drops.
    #[allow(clippy::too_many_arguments)]
    pub async fn borrow_guard(
        &self,
        agent: &AgentId,
        agent_name: &str,
        path: &Path,
        shown: &str,
        mode: BorrowMode,
        glob: Option<&str>,
        symbol: Option<&str>,
        current: Option<&str>,
        proposed: Option<&str>,
    ) -> Result<BorrowGuard, String> {
        let key = ledger_key(path).await;
        let matcher = compile_glob(glob)?;
        let scope = resolve_borrow_scope(&key, symbol, current, proposed).await;
        let res = {
            let mut table = self.borrows.lock().unwrap_or_else(|p| p.into_inner());
            table.try_insert(agent, agent_name, key, shown, mode, glob, matcher, scope)
        };
        match res {
            Ok((id, disjoint)) => {
                if disjoint {
                    self.disjoint_passes.fetch_add(1, Ordering::Relaxed);
                }
                Ok(BorrowGuard {
                    id,
                    borrows: self.borrows.clone(),
                })
            }
            Err(msg) => {
                self.conflict_retries.fetch_add(1, Ordering::Relaxed);
                Err(msg)
            }
        }
    }

    /// Release `agent`'s borrows on `path`.
    pub async fn release_path(&self, agent: &AgentId, path: &Path) -> bool {
        let key = ledger_key(path).await;
        let mut table = self.borrows.lock().unwrap_or_else(|p| p.into_inner());
        table.release_path(agent, &key)
    }

    /// Guard a shell command against active `&mut` borrows held by other agents
    /// using `pled_harness_risk::write_target_paths(command, cwd)`.
    pub async fn check_bash_command(
        &self,
        agent: &AgentId,
        command: &str,
        cwd: &Path,
    ) -> Result<(), String> {
        let targets = pled_harness_risk::write_target_paths(command, cwd);
        if targets.is_empty() {
            return Ok(());
        }
        let mut keys = Vec::with_capacity(targets.len());
        for target in targets {
            let key = ledger_key(&target).await;
            let shown = super::shown_path(&key, &fold_key(cwd));
            keys.push((key, shown));
        }
        let table = self.borrows.lock().unwrap_or_else(|p| p.into_inner());
        let mut saw_disjoint = false;
        for (key, shown) in &keys {
            if let Some(holder) = table.find_conflict(
                agent,
                key,
                BorrowMode::Exclusive,
                None,
                None,
                &BorrowScope::Whole,
            ) {
                let msg = format!(
                    "bash write target {shown} conflicts with active borrow: {}",
                    format_conflict(
                        shown,
                        holder,
                        BorrowMode::Exclusive,
                        None,
                        &BorrowScope::Whole
                    )
                );
                drop(table);
                self.conflict_retries.fetch_add(1, Ordering::Relaxed);
                return Err(msg);
            }
            if table.has_other_on_target(agent, key, None, None) {
                saw_disjoint = true;
            }
        }
        drop(table);
        if saw_disjoint {
            self.disjoint_passes.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Remove all borrows held by `agent` (e.g. when a subagent stops or finishes).
    pub fn release_agent(&self, agent: &AgentId) {
        let mut table = self.borrows.lock().unwrap_or_else(|p| p.into_inner());
        table.release_agent(agent);
    }
}
