//! Session and transcript statistics, localized only when a row is drawn.

use chrono::{Local, NaiveTime};
use pled_harness_i18n::{key, t};
use pled_harness_types::time::format_duration_ms;
use rand::Rng;

#[cfg(test)]
#[path = "stats_tests.rs"]
mod stats_tests;

/// Keep the unknown part first so a clipped label cannot look like a complete bill.
pub fn session_cost_label(usd: Option<f64>, unpriced: u32, decimals: usize) -> Option<String> {
    session_cost_display(usd, None, unpriced, decimals)
}

/// Formats session cost combining billed USD, reference API-equivalent estimate, and
/// any genuinely unpriced requests (models absent from pricing catalogs, e.g. `swe-2-1`).
pub fn session_cost_display(
    billed_usd: Option<f64>,
    estimated_api_usd: Option<f64>,
    unpriced: u32,
    decimals: usize,
) -> Option<String> {
    let billed = billed_usd.filter(|v| v.is_finite());
    let est = estimated_api_usd.filter(|v| v.is_finite() && *v > 0.0);
    match (billed, est, unpriced) {
        (None, None, 0) => None,
        (None, None, _) => Some(t!("app-stats-cost-unpriced")),
        (Some(b), None, 0) => Some(format!("${b:.decimals$}")),
        (Some(b), None, _) => Some(t!(
            "app-stats-cost-partial",
            cost = format!("${b:.decimals$}")
        )),
        (None, Some(e), _) => Some(t!(
            "app-stats-cost-about-api-compact",
            cost = format!("${e:.decimals$}")
        )),
        (Some(b), Some(e), _) => Some(t!(
            "app-stats-cost-about-api-compact",
            cost = format!("${:.decimals$}", b + e)
        )),
    }
}

/// The pacman verbs as Fluent keys, in one list: the English text lives only
/// in `locales/en/app.ftl`.
pub const PACMAN_VERB_KEYS: &[&str] = &[
    key!("app-stats-verb-munched"),
    key!("app-stats-verb-chomped"),
    key!("app-stats-verb-nibbled"),
    key!("app-stats-verb-crunched"),
    key!("app-stats-verb-gobbled"),
    key!("app-stats-verb-devoured"),
    key!("app-stats-verb-snacked"),
    key!("app-stats-verb-feasted"),
    key!("app-stats-verb-dotted"),
    key!("app-stats-verb-waka"),
    key!("app-stats-verb-chewed"),
    key!("app-stats-verb-gnawed"),
];

/// Index into the static Fluent keys, not a translated string per cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Verb(u8);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CellStats {
    Reasoning(u64),
    Stopped(u64),
    Completed {
        verb: Verb,
        duration_ms: u64,
        done: NaiveTime,
        tps: Option<f32>,
    },
}

impl CellStats {
    pub fn completed(duration_ms: u64, tps: Option<f32>) -> Self {
        const { assert!(PACMAN_VERB_KEYS.len() <= u8::MAX as usize) };
        Self::Completed {
            verb: Verb(rand::rng().random_range(0..PACMAN_VERB_KEYS.len() as u8)),
            duration_ms,
            done: Local::now().time(),
            tps,
        }
    }

    pub fn render(self) -> String {
        match self {
            Self::Reasoning(0) => "<1s".to_owned(),
            Self::Reasoning(secs) => super::activity::format_activity_secs(secs),
            Self::Stopped(0) => t!("app-events-stopped"),
            Self::Stopped(ms) => t!(
                "app-events-stopped-duration",
                duration = format_duration_ms(ms)
            ),
            Self::Completed {
                verb,
                duration_ms,
                done,
                tps,
            } => {
                let verb = pled_harness_i18n::tr(PACMAN_VERB_KEYS[usize::from(verb.0)]);
                let pattern = match t!("app-stats-clock").as_str() {
                    "24h" => "%H:%M",
                    _ => "%-I:%M %p",
                };
                let mut line = t!(
                    "app-stats-line",
                    verb = verb,
                    duration = format_duration_ms(duration_ms),
                    done = done.format(pattern).to_string()
                );
                if let Some(tps) = tps {
                    line.push_str(" · ");
                    line.push_str(&pled_harness_types::throughput::format_tps(tps));
                }
                line
            }
        }
    }
}
