//! Effort ladders learned from an endpoint's own 400.
//!
//! A gateway that does not take the level we sent answers with the values it
//! does take (`'reasoning_effort' must be one of: 'low', 'high', 'max'`). The
//! adapter retries once at the nearest of them ([`crate::effort_fallback`]) and
//! records the ladder here, per `(provider, model)`, so the picker and every later
//! request use the model's real levels from the start.
//!
//! Bounds: [`MAX_LADDERS`] entries, the oldest dropped first; the file is a few
//! kilobytes at the cap. Owner: the process (one instance, [`global`]); the
//! registry points it at a file next to the catalog cache, which is read once.
//! Nothing runs on a timer; a write happens when a ladder is learned.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use pled_harness_types::Effort;
use serde::{Deserialize, Serialize};

#[cfg(test)]
#[path = "learned_efforts_tests.rs"]
mod learned_efforts_tests;

/// Ladders kept; the oldest is dropped past it.
pub const MAX_LADDERS: usize = 256;
/// File name next to the catalog cache.
pub const FILE_NAME: &str = "effort_ladders.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    provider: String,
    model: String,
    levels: Vec<Effort>,
}

#[derive(Default)]
struct State {
    entries: VecDeque<Entry>,
    path: Option<PathBuf>,
}

#[derive(Default)]
pub struct LearnedLadders(Mutex<State>);

impl LearnedLadders {
    /// The ladder learned for `model` on `provider`.
    pub fn get(&self, provider: &str, model: &str) -> Option<Vec<Effort>> {
        let state = self.0.lock().unwrap_or_else(|p| p.into_inner());
        state
            .entries
            .iter()
            .find(|e| e.provider == provider && e.model == model)
            .map(|e| e.levels.clone())
    }

    /// Remember `levels` (weakest first) and save the file; an empty list is not a ladder.
    pub fn record(&self, provider: &str, model: &str, levels: Vec<Effort>) {
        if levels.is_empty() {
            return;
        }
        let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
        state
            .entries
            .retain(|e| !(e.provider == provider && e.model == model));
        while state.entries.len() >= MAX_LADDERS {
            state.entries.pop_front();
        }
        state.entries.push_back(Entry {
            provider: provider.to_string(),
            model: model.to_string(),
            levels,
        });
        if let Some(path) = state.path.clone() {
            save(&path, &state.entries);
        }
    }

    /// Keep the ladders in `path` from now on, after loading what it holds. A
    /// missing or unreadable file is an empty start.
    pub fn use_file(&self, path: PathBuf) {
        let loaded: Vec<Entry> = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
        for entry in loaded.into_iter().rev().take(MAX_LADDERS).rev() {
            // What this run already learned is newer than the file.
            if !state
                .entries
                .iter()
                .any(|e| e.provider == entry.provider && e.model == entry.model)
            {
                state.entries.push_front(entry);
            }
        }
        while state.entries.len() > MAX_LADDERS {
            state.entries.pop_front();
        }
        state.path = Some(path);
    }
}

fn save(path: &Path, entries: &VecDeque<Entry>) {
    let Ok(bytes) = serde_json::to_vec(entries) else {
        return;
    };
    let tmp = path.with_extension("json.tmp");
    let written = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if let Err(err) = written {
        log::warn!("effort ladders not saved to {}: {err}", path.display());
    }
}

/// The process-wide instance every adapter records into.
pub fn global() -> &'static LearnedLadders {
    static GLOBAL: OnceLock<LearnedLadders> = OnceLock::new();
    GLOBAL.get_or_init(LearnedLadders::default)
}
