//! The branch mark of the status row: `SessionMeta.git_branch` + `git_dirty`.
//!
//! Refreshed on a client attach and after a turn that dispatched a tool which
//! writes files or runs commands ([`ToolKind::Edit`] / [`ToolKind::Exec`]) —
//! never on a timer, never on the turn path: the probe (`git status`, bounded
//! by `pled_harness_vcs::GIT_TIMEOUT` and a small output cap) runs on a detached task
//! and lands as a `SessionUpdated` only when the mark changed. Requests that
//! arrive while a probe runs coalesce into one follow-up probe.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use pled_harness_tools::ToolKind;
use pled_harness_types::Event;

use crate::session::Session;

/// Per-session refresh bookkeeping; owned by [`Session`], freed with it.
#[derive(Debug, Default)]
pub(crate) struct GitMark {
    /// A file-writing or command-running tool was dispatched since the last
    /// turn end.
    stale: AtomicBool,
    flight: Mutex<Flight>,
}

#[derive(Debug, Default)]
struct Flight {
    running: bool,
    /// Asked again while running: the worktree may have changed after the
    /// running probe read it.
    again: bool,
}

impl GitMark {
    /// Called when a tool of `kind` is dispatched.
    pub(crate) fn note_tool(&self, kind: ToolKind) {
        match kind {
            ToolKind::Edit | ToolKind::Exec => self.stale.store(true, Ordering::Relaxed),
            ToolKind::ReadOnly | ToolKind::Network | ToolKind::Control => {}
        }
    }

    /// Whether the caller should start a probe (`false`: one is running and
    /// will run once more).
    fn begin(&self) -> bool {
        let mut f = self.flight.lock().unwrap_or_else(|p| p.into_inner());
        if f.running {
            f.again = true;
            false
        } else {
            f.running = true;
            true
        }
    }

    /// Whether the probe that just finished must run again.
    fn finish(&self) -> bool {
        let mut f = self.flight.lock().unwrap_or_else(|p| p.into_inner());
        if f.again {
            f.again = false;
            true
        } else {
            f.running = false;
            false
        }
    }
}

/// Turn end: refresh only when the turn wrote files or ran commands.
pub(crate) fn refresh_after_turn(session: &Arc<Session>) {
    if session.git_mark.stale.swap(false, Ordering::Relaxed) {
        refresh(session);
    }
}

/// Probe the worktree on a detached task and publish a changed mark. Holds
/// only a `Weak` across the probe, so a closing session is not kept alive.
pub(crate) fn refresh(session: &Arc<Session>) {
    if !session.git_mark.begin() {
        return;
    }
    let weak = Arc::downgrade(session);
    tokio::spawn(async move {
        loop {
            let Some(cwd) = weak.upgrade().map(|s| s.meta().cwd) else {
                return;
            };
            // Not a repo, no git, a timeout or a failure: no mark rather than
            // a guessed one.
            let dirty = pled_harness_vcs::is_dirty(&cwd).await.ok();
            // `.git/HEAD` lookup up the ancestors: a handful of stats and one
            // small read, still kept off the async workers (network mounts).
            let branch = tokio::task::spawn_blocking(move || crate::prompt::git_branch(&cwd))
                .await
                .unwrap_or_default();
            let Some(session) = weak.upgrade() else {
                return;
            };
            apply(&session, branch, dirty).await;
            if !session.git_mark.finish() {
                return;
            }
        }
    });
}

/// Store the probed mark; emit `SessionUpdated` when it changed, and persist
/// when the branch did (the dirty flag is live state only). The persist is a
/// narrow `git_branch` update — never an upsert of this meta clone, which a
/// concurrent rename/model switch may already have outdated and which would
/// recreate a row deleted meanwhile — and is skipped once the session closed.
async fn apply(session: &Session, branch: Option<String>, dirty: Option<bool>) {
    let (meta, branch_changed) = {
        let mut m = session.meta.write().unwrap_or_else(|p| p.into_inner());
        let branch_changed = m.git_branch != branch;
        if !branch_changed && m.git_dirty == dirty {
            return;
        }
        m.git_branch = branch;
        m.git_dirty = dirty;
        (m.clone(), branch_changed)
    };
    let branch = meta.git_branch.clone();
    session.events.emit(Event::SessionUpdated(meta));
    if !branch_changed || session.closed.load(Ordering::SeqCst) {
        return;
    }
    if let Err(e) = session.store.set_session_branch(&session.id, branch).await {
        log::warn!("cannot persist the branch of {}: {e}", session.id);
    }
}

#[cfg(test)]
#[path = "git_mark_tests.rs"]
mod git_mark_tests;
