//! Fixed-window request counter per client address, shared by the telemetry and the alive
//! routes.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_secs(3600);
/// Addresses tracked at once; past it, expired windows are dropped and, if the table is still
/// full, new addresses are refused until some expire.
const MAX_TRACKED_IPS: usize = 4096;

/// At most `max` requests per client address (IPv6 by its /64) and hour. Memory: at most
/// [`MAX_TRACKED_IPS`] entries, pruned lazily when full; nothing runs while idle.
pub(crate) struct PostLimit {
    max: u32,
    seen: Mutex<HashMap<IpAddr, (Instant, u32)>>,
}

impl PostLimit {
    pub(crate) fn new(max: u32) -> Self {
        Self {
            max,
            seen: Mutex::default(),
        }
    }

    pub(crate) fn allow(&self, ip: IpAddr, now: Instant) -> bool {
        let key = match ip {
            IpAddr::V6(v6) => IpAddr::V6((u128::from(v6) & !((1u128 << 64) - 1)).into()),
            v4 => v4,
        };
        let Ok(mut map) = self.seen.lock() else {
            return false;
        };
        if map.len() >= MAX_TRACKED_IPS && !map.contains_key(&key) {
            map.retain(|_, (start, _)| now.saturating_duration_since(*start) < WINDOW);
            if map.len() >= MAX_TRACKED_IPS {
                return false;
            }
        }
        let entry = map.entry(key).or_insert((now, 0));
        if now.saturating_duration_since(entry.0) >= WINDOW {
            *entry = (now, 0);
        }
        entry.1 += 1;
        entry.1 <= self.max
    }
}
