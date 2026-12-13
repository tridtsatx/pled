//! Runtime and provider statistics, including the daemon's JSON benchmark counters.
//!
//! Computed on request only (the bench driver polls about once per second); there is no
//! timer and nothing is cached or retained here. Every call walks the live sessions once,
//! so cost is O(sessions + agents + tasks).
//!
//! Keys: `sessions`, `agents{live,finished,streaming}`, `tasks{running,terminal}`,
//! `store_queue_depth`, `provider_gate{queued,in_flight}` (`in_flight` is 0 until the
//! provider gate reports it), `broadcast[{session,receivers}]`,
//! `process{rss_kb,threads}` (both 0 where neither `/proc` nor the macOS process API is available).

use std::sync::atomic::Ordering as AtomicOrdering;

use serde_json::{Value, json};

use super::Core;
use super::process_stats as process;

impl Core {
    /// What the process is holding right now, and how long session setup has
    /// been taking. This is the number behind "the session is big now" — resume
    /// is the one place where a long conversation is turned back into resident
    /// state, so its cost has to be visible to be trusted.
    pub fn runtime_stats(&self) -> pled_harness_types::RuntimeStats {
        let sessions = match self.sessions.read() {
            Ok(s) => s,
            Err(p) => p.into_inner(),
        };
        let mut stats = pled_harness_types::RuntimeStats {
            sessions_resident: sessions.len(),
            ..pled_harness_types::RuntimeStats::default()
        };
        for session in sessions.values() {
            let agents = match session.agents.read() {
                Ok(a) => a,
                Err(p) => p.into_inner(),
            };
            stats.agents_resident += agents.len();
            for agent in agents.values() {
                if let Ok(transcript) = agent.transcript.lock() {
                    stats.transcript_bytes += transcript.tail_bytes();
                    stats.transcript_items += transcript.tail.len() as u64;
                }
                if agent.is_running() {
                    stats.agents_running += 1;
                }
            }
        }
        stats.resume = self.resume_hist.snapshot();
        stats.launches = pled_harness_types::agent_launch_stats();
        stats.history_pages = self.history_pages.load(AtomicOrdering::Relaxed);
        stats.store = self.deps.store.stats();
        stats
    }

    /// Core and provider instrumentation together: one round trip for
    /// everything a client can ask about how the process is doing.
    pub fn stats(
        &self,
    ) -> (
        pled_harness_types::RuntimeStats,
        pled_harness_types::ProviderStats,
    ) {
        (
            self.runtime_stats(),
            pled_harness_provider::provider_stats(),
        )
    }

    /// Record how long a session open took. Called by the open path, which is
    /// the only place that knows the boundary.
    pub(crate) fn record_resume(&self, elapsed: std::time::Duration) {
        self.resume_hist.record_duration(elapsed);
    }

    pub(crate) fn record_history_page(&self) {
        self.history_pages.fetch_add(1, AtomicOrdering::Relaxed);
    }

    pub fn debug_stats(&self) -> Value {
        let sessions: Vec<_> = match self.sessions.read() {
            Ok(s) => s.values().cloned().collect(),
            Err(p) => p.into_inner().values().cloned().collect(),
        };

        let (mut live, mut finished, mut streaming) = (0u64, 0u64, 0u64);
        let mut broadcast = Vec::with_capacity(sessions.len());
        for session in &sessions {
            let agents: Vec<_> = session
                .agents
                .read()
                .map(|a| a.values().cloned().collect())
                .unwrap_or_default();
            for agent in agents {
                if agent.status().is_live() {
                    live += 1;
                } else {
                    finished += 1;
                }
                if agent.is_running() {
                    streaming += 1;
                }
            }
            broadcast.push(json!({
                "session": session.id.to_string(),
                "receivers": session.events.receiver_count(),
            }));
        }

        let tasks = self.deps.tasks.list(None);
        let running = tasks
            .iter()
            .filter(|t| t.status == pled_harness_types::TaskStatus::Running)
            .count();

        let registry = self.providers();
        let queued: usize = registry
            .ids()
            .iter()
            .filter_map(|id| registry.get(id))
            .map(|p| p.queue_depth())
            .sum();

        json!({
            "sessions": sessions.len(),
            "agents": { "live": live, "finished": finished, "streaming": streaming },
            "tasks": { "running": running, "terminal": tasks.len() - running },
            "store_queue_depth": self.deps.store.queue_depth(),
            "provider_gate": { "queued": queued, "in_flight": 0 },
            "broadcast": broadcast,
            "process": { "rss_kb": process::rss_kb(), "threads": process::thread_count() },
        })
    }
}

#[cfg(test)]
#[path = "stats_tests.rs"]
mod stats_tests;
