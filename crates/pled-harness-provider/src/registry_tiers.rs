//! The answers of [`crate::registry::ProviderRegistry::model_tier`], kept: rating a route
//! rates its provider's whole list, and the profile lookup asks on every step.
//!
//! Cap: [`TIER_CACHE_CAP`] routes, cleared on overflow. Owner: the registry (its clones
//! share one cache). Invalidation: any change of the catalog lists in memory (the catalog
//! cache's generation), a new reference index (models.dev), and a config reload
//! ([`TierCache::clear`]): those are the inputs a rating reads.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use pled_harness_types::{ModelRoute, ModelTier};

use crate::reference::ReferenceIndex;

/// Routes kept before the cache starts over.
pub(crate) const TIER_CACHE_CAP: usize = 256;

#[derive(Default)]
pub(crate) struct TierCache(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    catalog_generation: u64,
    /// The index the answers were rated against; `Weak` so a replaced one is not kept alive.
    reference: Option<Weak<ReferenceIndex>>,
    tiers: HashMap<ModelRoute, Option<ModelTier>>,
}

impl Inner {
    fn rated_against(&self, generation: u64, reference: Option<&Arc<ReferenceIndex>>) -> bool {
        self.catalog_generation == generation
            && match (&self.reference, reference) {
                (Some(kept), Some(now)) => Weak::ptr_eq(kept, &Arc::downgrade(now)),
                (None, None) => true,
                (Some(_), None) | (None, Some(_)) => false,
            }
    }
}

impl TierCache {
    /// The kept tier of `route`, or `rate()` kept for the next caller. `rate` runs
    /// without the lock; its answer is dropped when the inputs moved meanwhile.
    pub(crate) fn get_or_rate(
        &self,
        catalog_generation: impl Fn() -> u64,
        reference: Option<Arc<ReferenceIndex>>,
        route: &ModelRoute,
        rate: impl FnOnce() -> Option<ModelTier>,
    ) -> Option<ModelTier> {
        let generation = catalog_generation();
        {
            let mut inner = self.0.lock().unwrap_or_else(|p| p.into_inner());
            if !inner.rated_against(generation, reference.as_ref()) {
                inner.tiers.clear();
                inner.catalog_generation = generation;
                inner.reference = reference.as_ref().map(Arc::downgrade);
            } else if let Some(tier) = inner.tiers.get(route) {
                return *tier;
            }
        }
        let tier = rate();
        let mut inner = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if catalog_generation() == generation && inner.rated_against(generation, reference.as_ref())
        {
            if inner.tiers.len() >= TIER_CACHE_CAP {
                inner.tiers.clear();
            }
            inner.tiers.insert(route.clone(), tier);
        }
        tier
    }

    pub(crate) fn clear(&self) {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .tiers
            .clear();
    }
}

#[cfg(test)]
#[path = "registry_tiers_tests.rs"]
mod registry_tiers_tests;
