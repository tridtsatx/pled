//! A provider's daily discount window on one model ("40% off Credits between
//! 22:00 and 08:00"). Pure clock arithmetic: the caller passes the instant, so
//! nothing here reads a clock or ticks.

use serde::{Deserialize, Serialize};

#[cfg(test)]
#[path = "promo_tests.rs"]
mod promo_tests;

const DAY_SECS: i64 = 86_400;
const DAY_MINS: u16 = 1_440;

/// A discount that repeats every day between two clock times of the provider's
/// own time zone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Promo {
    /// Percent taken off the model's price (`60` = 60% off).
    pub percent: u8,
    /// Window start, minutes after midnight in the provider's zone.
    pub from_min: u16,
    /// Window end, minutes after midnight in the provider's zone; a smaller
    /// number than `from_min` means the window runs past midnight.
    pub to_min: u16,
    /// The provider's zone as minutes east of UTC (`480` = UTC+8).
    pub utc_offset_min: i16,
    /// Short human note, shown in a tooltip.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// Where a [`Promo`] stands at an instant. Both instants are Unix seconds and
/// belong to the same window: the one running now, or the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromoPhase {
    Active { from: i64, until: i64 },
    Upcoming { from: i64, until: i64 },
}

impl PromoPhase {
    pub fn is_active(self) -> bool {
        matches!(self, Self::Active { .. })
    }

    /// The next instant the phase flips: the window's end while active, its
    /// start otherwise.
    pub fn next_boundary(self) -> i64 {
        match self {
            Self::Active { until, .. } => until,
            Self::Upcoming { from, .. } => from,
        }
    }
}

impl Promo {
    /// A window with a sane percent, minutes inside a day and a non-empty span.
    pub fn is_valid(&self) -> bool {
        (1..=99).contains(&self.percent)
            && self.from_min < DAY_MINS
            && self.to_min < DAY_MINS
            && self.from_min != self.to_min
    }

    /// Length of one window in seconds.
    pub fn window_secs(&self) -> i64 {
        let span =
            (i64::from(self.to_min) - i64::from(self.from_min)).rem_euclid(i64::from(DAY_MINS));
        span * 60
    }

    /// The window running at `now` (Unix seconds), or the next one.
    pub fn phase(&self, now: i64) -> PromoPhase {
        let zone_secs = now + i64::from(self.utc_offset_min) * 60;
        let second_of_day = zone_secs.rem_euclid(DAY_SECS);
        let start = i64::from(self.from_min) * 60;
        let len = self.window_secs();
        let since_start = (second_of_day - start).rem_euclid(DAY_SECS);
        if since_start < len {
            let from = now - since_start;
            return PromoPhase::Active {
                from,
                until: from + len,
            };
        }
        let from = now + (start - second_of_day).rem_euclid(DAY_SECS);
        PromoPhase::Upcoming {
            from,
            until: from + len,
        }
    }
}
