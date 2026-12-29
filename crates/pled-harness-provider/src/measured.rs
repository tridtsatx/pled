//! Output speeds Pled Harness measured per model, held in memory so every model
//! list ([`crate::ProviderRegistry::enrich_models`]) carries them as
//! `ModelInfo.measured_tps` without a store read.
//!
//! A mirror of the store's `model_throughput` table: the daemon seeds it from
//! the table at startup and writes each new mean through after a request. Capped
//! at [`MAX_ENTRIES`] like the table; the registry owns it. A route's slot also
//! holds a smaller context window observed on rejection, in memory only: an
//! endpoint can change limits, so never write this over the provider's catalog.

use std::collections::HashMap;
use std::sync::RwLock;

use pled_harness_types::{ModelInfo, ModelRoute};

#[cfg(test)]
#[path = "measured_tests.rs"]
mod measured_tests;

/// Same bound as the store's table.
pub const MAX_ENTRIES: usize = 512;

#[derive(Debug, Default)]
struct Measurement {
    tps: Option<f32>,
    /// Smaller hard limit observed on rejection (only shrinks).
    window: Option<u32>,
    /// Live context window reported by the serving transport (e.g. ACP `usage_update.size`).
    /// Overrides missing or stale catalog metadata; still capped by `window`.
    reported_window: Option<u32>,
}

#[derive(Debug, Default)]
pub struct MeasuredSpeeds {
    by_route: RwLock<HashMap<ModelRoute, Measurement>>,
}

impl MeasuredSpeeds {
    /// Records `tps` for (`provider`, `model`). At the cap a new route is
    /// dropped rather than evicting one: the store's table decides what ages
    /// out, and the next daemon start reloads from it.
    pub fn set(&self, provider: &str, model: &str, tps: f32) {
        if !tps.is_finite() || tps <= 0.0 {
            return;
        }
        let mut map = self.by_route.write().unwrap_or_else(|p| p.into_inner());
        let key = ModelRoute::new(provider, model);
        if map.len() < MAX_ENTRIES || map.contains_key(&key) {
            map.entry(key).or_default().tps = Some(tps);
        }
    }

    pub fn get(&self, provider: &str, model: &str) -> Option<f32> {
        self.by_route
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(&ModelRoute::new(provider, model))
            .and_then(|row| row.tps)
    }

    pub(crate) fn limit_window(&self, route: &ModelRoute, limit: u32) {
        let mut map = self.by_route.write().unwrap_or_else(|p| p.into_inner());
        if map.len() < MAX_ENTRIES || map.contains_key(route) {
            let row = map.entry(route.clone()).or_default();
            row.window = Some(limit.min(row.window.unwrap_or(limit)));
        }
    }

    pub(crate) fn report_window(&self, route: &ModelRoute, window: u32) {
        let mut map = self.by_route.write().unwrap_or_else(|p| p.into_inner());
        if map.len() < MAX_ENTRIES || map.contains_key(route) {
            map.entry(route.clone()).or_default().reported_window = Some(window);
        }
    }

    pub(crate) fn reported_window(&self, route: &ModelRoute) -> Option<u32> {
        self.by_route
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(route)
            .and_then(|row| row.reported_window)
    }

    pub(crate) fn forget_windows(&self, provider: &str) {
        let mut map = self.by_route.write().unwrap_or_else(|p| p.into_inner());
        map.retain(|route, row| {
            if route.provider == provider {
                row.window = None;
                row.reported_window = None;
            }
            row.window.is_some() || row.reported_window.is_some() || row.tps.is_some()
        });
    }

    pub(crate) fn window(&self, route: &ModelRoute, catalog: Option<u32>) -> Option<u32> {
        let map = self.by_route.read().unwrap_or_else(|p| p.into_inner());
        let row = map.get(route);
        let base = row.and_then(|r| r.reported_window).or(catalog);
        let limit = row.and_then(|r| r.window);
        base.into_iter().chain(limit).min()
    }

    /// Apply observations after resolving the catalog, before assigning tiers.
    pub fn apply(&self, models: &mut [ModelInfo]) {
        let map = self.by_route.read().unwrap_or_else(|p| p.into_inner());
        if map.is_empty() {
            return;
        }
        for model in models {
            if let Some(row) = map.get(&model.route) {
                model.measured_tps = row.tps.or(model.measured_tps);
                let base = row.reported_window.or(model.context_window);
                model.context_window = base.into_iter().chain(row.window).min();
            }
        }
    }
}
