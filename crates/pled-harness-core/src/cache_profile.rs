//! What the economy knows about a route's prompt cache (spec
//! `2026-12-11-context-economy-design.md` §6), in layers: what the provider documents
//! (`Provider::cache_profile_hint`), the built-in prior of the route
//! (`pled_harness_provider::cache_priors`, produced by `pled calibrate`) over it, and what the
//! daemon observed on real traffic ([`observe`]) on top.

mod observe;

use pled_harness_provider::cache_priors::CachePriors;
use pled_harness_types::{CacheProfile, ModelRoute};

use crate::session::Session;

pub(crate) use observe::{Tracker, observe_response};

impl Session {
    /// The cache profile of `route`: its prior ([`Session::cache_prior`]), then the evidence of
    /// this daemon's traffic on top. Cheap: a scan of the small priors table and two map reads.
    pub fn cache_profile(&self, route: &ModelRoute) -> CacheProfile {
        let mut profile = self.cache_prior(route);
        if let Some(evidence) = self
            .providers
            .cache_board()
            .get(&route.provider, &route.model)
        {
            evidence.apply(&mut profile);
        }
        profile
    }

    /// What is known about `route`'s cache before any traffic: the priors table's entry over
    /// what the provider documents, each field falling back to [`CacheProfile::default`]. The
    /// documented layer matters where the table leaves a field unknown: Anthropic's
    /// `mid_edit = Rejected` is what makes the request drop the thinking after a cut.
    pub fn cache_prior(&self, route: &ModelRoute) -> CacheProfile {
        let documented = self
            .providers
            .get(&route.provider)
            .and_then(|p| p.cache_profile_hint(&route.model))
            .unwrap_or_default();
        CachePriors::builtin().profile_over(&route.provider, &route.model, documented)
    }
}

#[cfg(test)]
#[path = "cache_profile_tests.rs"]
mod cache_profile_tests;
