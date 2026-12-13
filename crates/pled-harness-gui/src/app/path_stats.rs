//! What the daemon said about the paths the conversation names (`Request::StatPaths`): which
//! exist, and what they are. File cards and clickable paths in the transcript draw from it.
//!
//! * Key: the path as written (relative ones resolve against the session's cwd), so a path is
//!   asked once per session, not once per frame or per message.
//! * Cap: [`MAX_KNOWN`] answers, oldest dropped first; a dropped path is asked again if a
//!   message still shows it. Requests in flight are bounded by what was asked
//!   (`MAX_STAT_PATHS` per request).
//! * Invalidation: [`PathStats::clear`] when the session is left or its context is cleared;
//!   a file created later is not noticed until then (the answer is per session).
//! * Owner: `AppModel`.

use std::collections::{HashMap, HashSet, VecDeque};

use pled_harness_types::{MAX_STAT_PATHS, PathStat};

/// Answers kept (found and missing alike); a few hundred bytes each.
pub const MAX_KNOWN: usize = 4096;

#[derive(Debug, Default)]
pub struct PathStats {
    /// `None`: asked, and it does not exist (or is not served).
    known: HashMap<String, Option<PathStat>>,
    order: VecDeque<String>,
    pending: HashSet<String>,
    /// Moves whenever an answer lands, so a view knows to look again.
    generation: u64,
}

impl PathStats {
    /// The stat of `asked` when it is known to exist.
    pub fn get(&self, asked: &str) -> Option<&PathStat> {
        self.known.get(asked).and_then(Option::as_ref)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The paths among `paths` to ask the daemon about (neither known nor in flight), in
    /// requests of at most `MAX_STAT_PATHS`; they are booked as in flight.
    pub fn begin<'a>(&mut self, paths: impl IntoIterator<Item = &'a str>) -> Vec<Vec<String>> {
        let mut ask: Vec<String> = Vec::new();
        for path in paths {
            if self.known.contains_key(path) || self.pending.contains(path) {
                continue;
            }
            self.pending.insert(path.to_owned());
            ask.push(path.to_owned());
        }
        ask.chunks(MAX_STAT_PATHS).map(<[String]>::to_vec).collect()
    }

    /// The daemon's answer to `asked`: the paths it returned exist, the rest do not.
    pub fn land(&mut self, asked: Vec<String>, stats: Vec<PathStat>) {
        let mut found: HashMap<String, PathStat> = stats
            .into_iter()
            .map(|stat| (stat.asked.clone(), stat))
            .collect();
        for path in asked {
            // A `clear` in between forgot the request: the answer is for another session.
            if !self.pending.remove(&path) {
                continue;
            }
            let stat = found.remove(&path);
            self.remember(path, stat);
        }
        self.generation += 1;
    }

    /// The request failed: its paths count as missing until the next [`Self::clear`], so a
    /// failing daemon is not asked again on every sync.
    pub fn fail(&mut self, asked: Vec<String>) {
        self.land(asked, Vec::new());
    }

    pub fn clear(&mut self) {
        self.known.clear();
        self.order.clear();
        self.pending.clear();
        self.generation += 1;
    }

    fn remember(&mut self, path: String, stat: Option<PathStat>) {
        if self.known.insert(path.clone(), stat).is_none() {
            self.order.push_back(path);
        }
        while self.order.len() > MAX_KNOWN {
            if let Some(old) = self.order.pop_front() {
                self.known.remove(&old);
            }
        }
    }
}

#[cfg(test)]
#[path = "path_stats_tests.rs"]
mod path_stats_tests;
