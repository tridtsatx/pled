//! What real traffic taught about each route's prompt cache, held in memory so
//! `Session::cache_profile` reads it without a store round trip.
//!
//! A mirror of the store's `cache_evidence` table: the daemon seeds it at startup, the turn
//! loop folds one observation per response into it ([`CacheBoard::observe`]) and writes a
//! route's row back only when [`CacheBoard::observe`] says it is time (every
//! [`PERSIST_EVERY`] changes, or at once when a lifetime bound or a cut moved: those are rare
//! and the expensive ones to relearn). Capped at [`MAX_ENTRIES`] like the table; the registry
//! owns it.

use std::collections::HashMap;
use std::sync::RwLock;

use pled_harness_types::cache_evidence::{CacheEvidence, CacheObservation};

#[cfg(test)]
#[path = "cache_board_tests.rs"]
mod cache_board_tests;

/// Same bound as the store's table.
pub const MAX_ENTRIES: usize = 512;
/// Changes of a route's `p_hit` kept in memory before its row is written.
pub const PERSIST_EVERY: u32 = 8;

#[derive(Clone, Copy, Default)]
struct Slot {
    evidence: CacheEvidence,
    /// Changes folded since the row was last handed out for writing.
    unsaved: u32,
}

#[derive(Default)]
pub struct CacheBoard {
    by_route: RwLock<HashMap<(String, String), Slot>>,
}

impl CacheBoard {
    /// Loads a persisted row. At the cap a new route is dropped, as in `MeasuredSpeeds`:
    /// the table decides what ages out and the next start reloads from it.
    pub fn seed(&self, provider: &str, model: &str, evidence: CacheEvidence) {
        let mut map = self.by_route.write().unwrap_or_else(|p| p.into_inner());
        let key = (provider.to_string(), model.to_string());
        if map.len() < MAX_ENTRIES || map.contains_key(&key) {
            map.insert(
                key,
                Slot {
                    evidence,
                    unsaved: 0,
                },
            );
        }
    }

    pub fn get(&self, provider: &str, model: &str) -> Option<CacheEvidence> {
        self.by_route
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(&(provider.to_string(), model.to_string()))
            .map(|slot| slot.evidence)
    }

    /// Folds `obs` into the route's evidence. `Some(row)` when the row should be written now.
    pub fn observe(
        &self,
        provider: &str,
        model: &str,
        obs: CacheObservation,
        min_cacheable: u32,
    ) -> Option<CacheEvidence> {
        let mut map = self.by_route.write().unwrap_or_else(|p| p.into_inner());
        let key = (provider.to_string(), model.to_string());
        if map.len() >= MAX_ENTRIES && !map.contains_key(&key) {
            return None;
        }
        let slot = map.entry(key).or_default();
        let before = slot.evidence;
        if !slot.evidence.fold(obs, min_cacheable) {
            return None;
        }
        slot.unsaved += 1;
        let rare = (before.ttl_lo_secs, before.ttl_hi_secs, before.cuts)
            != (
                slot.evidence.ttl_lo_secs,
                slot.evidence.ttl_hi_secs,
                slot.evidence.cuts,
            );
        if rare || slot.unsaved >= PERSIST_EVERY {
            slot.unsaved = 0;
            return Some(slot.evidence);
        }
        None
    }
}
