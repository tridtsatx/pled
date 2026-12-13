//! Process-wide cache of loaded rule sets, so sessions in one project share one set.
//!
//! Key: the rule files' [`Fingerprint`] (options plus path, mtime and size of every
//! rule file), so a changed file or `[rules]` config is a different key and the old
//! set simply stops being asked for. Values are `Weak`: the sessions that use a set
//! own it, and it is freed when the last of them closes or switches to another
//! fingerprint. Cap: [`MAX_CACHED_SETS`] entries (dead ones pruned first, then the
//! least recently used); past the cap further distinct sets are just not shared.
//! Owner: this module. Nothing here runs on a timer.

use std::sync::{Arc, Mutex, Weak};

use pled_harness_rules::{Fingerprint, LoadOptions, RuleSet};

/// Distinct rule sets (different project rule files or `[rules]` config) tracked.
pub const MAX_CACHED_SETS: usize = 8;

#[derive(Default)]
pub(super) struct SetCache {
    /// Most recently used last.
    entries: Vec<(Fingerprint, Weak<RuleSet>)>,
}

impl SetCache {
    /// The live set for `fingerprint`, or the one `load` builds (kept as the newest
    /// entry).
    pub(super) fn get_or_load(
        &mut self,
        fingerprint: &Fingerprint,
        load: impl FnOnce() -> Arc<RuleSet>,
    ) -> Arc<RuleSet> {
        self.entries.retain(|(_, set)| set.strong_count() > 0);
        if let Some(at) = self.entries.iter().position(|(fp, _)| fp == fingerprint)
            && let Some(set) = self.entries[at].1.upgrade()
        {
            let entry = self.entries.remove(at);
            self.entries.push(entry);
            return set;
        }
        let set = load();
        if self.entries.len() >= MAX_CACHED_SETS {
            self.entries.remove(0);
        }
        self.entries
            .push((fingerprint.clone(), Arc::downgrade(&set)));
        set
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }
}

static SETS: Mutex<SetCache> = Mutex::new(SetCache {
    entries: Vec::new(),
});

/// The shared set for `opts` (whose fingerprint is `fingerprint`), loaded at most
/// once while any session still uses it. Blocking: reads rule files.
pub(super) fn shared_set(fingerprint: &Fingerprint, opts: &LoadOptions) -> Arc<RuleSet> {
    let mut cache = SETS.lock().unwrap_or_else(|p| p.into_inner());
    cache.get_or_load(fingerprint, || {
        let loaded = RuleSet::load(opts);
        for err in &loaded.errors {
            log::warn!("style-guard rule skipped: {err}");
        }
        Arc::new(loaded.set)
    })
}
