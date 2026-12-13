//! When to spend a saved ChatGPT usage reset by itself: a port of oh-my-pi's
//! `session/codex-auto-reset` planner for the one account a Pled provider holds.
//! Pure: a function of its inputs, no IO, no clock.
//!
//! A credit is scarce and perishable, so two rules balance wasting one on a window
//! that would have healed anyway against letting one expire unspent:
//!
//! - **blocked** ([`Trigger::Blocked`] only): a turn got a usage-limit 429. Spend the
//!   soonest-expiring credit when the limit would stay for at least
//!   `min_blocked_minutes` and more than `keep_credits` credits are banked.
//! - **salvage** (any trigger): the soonest credit expires within the horizon and a
//!   chat window is at least a quarter used, so a reset gives real quota back. A
//!   credit within [`IMMINENT_EXPIRY_MS`] of expiry is spent whatever the usage and
//!   whatever `keep_credits` says: keeping one that is about to die preserves nothing.
//!
//! A 429 does not say which window blocked the account, and the status of the two
//! windows cannot tell either (both read exhausted), so the blocking window is found
//! from the used fraction of each, or from the scale of the reset time.

use std::collections::HashMap;

use pled_harness_types::{CodexConfig, RateWindowInfo, ResetCredits};

#[cfg(test)]
#[path = "plan_tests.rs"]
mod plan_tests;

/// A chat window counts as exhausted from this used fraction on.
pub const WINDOW_EXHAUSTED_MIN_FRACTION: f64 = 0.999;
/// A weekly reset is never further than one window (7 days) away; an hour of slack for skew.
pub const MAX_PLAUSIBLE_WEEKLY_REMAINING_MS: i64 = 7 * 24 * 3_600_000 + 3_600_000;
/// A 5-hour reset is never further than one window away; an hour of slack for skew.
pub const MAX_PLAUSIBLE_PRIMARY_REMAINING_MS: i64 = 5 * 3_600_000 + 3_600_000;
/// How far a live 429 deadline may lie past the reported resets before it counts as a
/// later window: the server rounds it.
pub const LIVE_HINT_TOLERANCE_MS: i64 = 5 * 60_000;
/// The last-chance horizon: a credit this close to expiry is spent regardless of usage.
pub const IMMINENT_EXPIRY_MS: i64 = 5 * 60_000;
/// Below this use of both windows a salvage restores too little to bother.
pub const SALVAGE_MIN_USED_FRACTION: f64 = 0.25;
/// How long an episode waits after a refusal that leaves the credit banked.
pub const RETRY_DEFER_MS: i64 = 30 * 60_000;
/// Windows older than this say nothing about the account's use now.
pub const WINDOWS_FRESH_MS: i64 = 10 * 60_000;
/// Attempts on one account closer than this are one attempt (a key drifting over a
/// minute boundary must not spend twice).
pub const ATTEMPT_COOLDOWN_MS: i64 = 60_000;
/// Episode keys are minute-bucketed, which absorbs the jitter of reset and expiry times.
const BUCKET_MS: i64 = 60_000;
/// Entries each ledger map may hold; the oldest goes first.
const LEDGER_CAP: usize = 64;

/// What woke the planner. A sweep may only salvage; a block may also restore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Blocked,
    Sweep,
}

/// What a spend is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// A usage-limit 429 stopped the turn.
    Blocked,
    /// The credit was about to expire.
    Expiring,
}

/// The chat windows of a ChatGPT plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatWindow {
    FiveHour,
    Weekly,
}

/// The planner's reading of `[provider.codex]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub enabled: bool,
    pub min_blocked_ms: i64,
    pub keep_credits: u32,
    /// `0` leaves only the last-chance horizon.
    pub salvage_horizon_ms: i64,
}

impl From<&CodexConfig> for Settings {
    fn from(config: &CodexConfig) -> Self {
        Self {
            enabled: config.auto_redeem,
            min_blocked_ms: i64::from(config.min_blocked_minutes) * 60_000,
            keep_credits: config.keep_credits,
            salvage_horizon_ms: i64::from(config.salvage_horizon_hours) * 3_600_000,
        }
    }
}

/// One chat window as the planner reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub kind: ChatWindow,
    /// `0.0..=1.0`.
    pub used: f64,
    pub resets_at_ms: Option<i64>,
}

/// The chat windows among a response's usage windows. The 5-hour and weekly windows
/// are named by their label; anything else is placed by its slot (the first the
/// 5-hour, the second the weekly), the way the headers report them.
pub fn chat_windows(windows: &[RateWindowInfo]) -> Vec<Window> {
    windows
        .iter()
        .enumerate()
        .filter(|(_, w)| w.utilization.is_finite())
        .map(|(index, w)| Window {
            kind: match w.id.trim().to_ascii_lowercase().as_str() {
                "5h" | "primary" => ChatWindow::FiveHour,
                "7d" | "secondary" => ChatWindow::Weekly,
                _ if index == 0 => ChatWindow::FiveHour,
                _ => ChatWindow::Weekly,
            },
            used: w.utilization.clamp(0.0, 1.0),
            resets_at_ms: w.resets_at.map(|secs| secs.saturating_mul(1000)),
        })
        .collect()
}

/// Which episodes were tried: process-wide per provider, so two sessions on one
/// account cannot both spend. Bounded; the oldest entries leave first.
#[derive(Clone, Debug, Default)]
pub struct Episodes {
    attempted: HashMap<String, i64>,
    deferred: HashMap<String, i64>,
    last_attempt_ms: Option<i64>,
}

impl Episodes {
    pub fn is_attempted(&self, key: &str) -> bool {
        self.attempted.contains_key(key)
    }

    /// The earliest time `key` may be tried again, when it was parked.
    pub fn deferred_until(&self, key: &str) -> Option<i64> {
        self.deferred.get(key).copied()
    }

    pub fn last_attempt_ms(&self) -> Option<i64> {
        self.last_attempt_ms
    }

    /// Recorded before the spend, so a failure in the middle cannot re-enter.
    pub fn record_attempt(&mut self, key: &str, now_ms: i64) {
        insert_capped(&mut self.attempted, key, now_ms);
        self.last_attempt_ms = Some(now_ms);
    }

    /// A refusal that left the credit banked: free the key and park the episode.
    pub fn defer(&mut self, key: &str, now_ms: i64) {
        self.attempted.remove(key);
        insert_capped(
            &mut self.deferred,
            key,
            now_ms.saturating_add(RETRY_DEFER_MS),
        );
    }
}

fn insert_capped(map: &mut HashMap<String, i64>, key: &str, value: i64) {
    if map.len() >= LEDGER_CAP
        && !map.contains_key(key)
        && let Some(oldest) = map
            .iter()
            .min_by_key(|(_, at)| **at)
            .map(|(k, _)| k.clone())
    {
        map.remove(&oldest);
    }
    map.insert(key.to_string(), value);
}

/// Everything the decision reads.
pub struct Input<'a> {
    pub now_ms: i64,
    pub trigger: Trigger,
    pub provider: &'a str,
    pub settings: Settings,
    /// Live: just read from the backend.
    pub credits: &'a ResetCredits,
    /// Fresh chat windows; empty when none are known.
    pub windows: &'a [Window],
    /// A blocked turn: when the 429 said the account opens again.
    pub live_unblock_ms: Option<i64>,
    pub episodes: &'a Episodes,
}

/// One credit to spend.
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub reason: Reason,
    /// Once-per-episode key; recorded before the spend.
    pub attempt_key: String,
    /// The soonest-expiring credit, which is the one a redeem takes.
    pub credit_id: Option<String>,
    /// Remaining life of that credit at planning time.
    pub expires_in_ms: Option<i64>,
    /// Blocked: how long the limit would have stayed.
    pub remaining_ms: Option<i64>,
    /// The window a spend restores, when known.
    pub window: Option<ChatWindow>,
}

/// Why no action came out of one rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    Disabled,
    NoCredits,
    NoExhaustedWindow,
    NoResetTime,
    ResetImplausible,
    ResetTooSoon,
    Reserve,
    NoExpiringCredit,
    WindowMostlyFree,
    AlreadyAttempted,
    Deferred,
    Cooldown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub action: Option<Action>,
    /// Diagnostics for the log and the tests.
    pub skipped: Vec<Skip>,
}

fn blocked_key(provider: &str, unblock_ms: i64) -> String {
    format!("block|{provider}|{}", unblock_ms.div_euclid(BUCKET_MS))
}

fn salvage_key(provider: &str, expires_ms: i64) -> String {
    format!("salvage|{provider}|{}", expires_ms.div_euclid(BUCKET_MS))
}

/// Soonest available credit that is still alive: `(id, expires at ms)`.
fn soonest_credit(credits: &ResetCredits, now_ms: i64) -> Option<(&str, i64)> {
    credits
        .credits
        .iter()
        .filter_map(|c| Some((c.id.as_str(), c.expires_at?.saturating_mul(1000))))
        .filter(|(_, expires_ms)| *expires_ms > now_ms)
        .min_by_key(|(_, expires_ms)| *expires_ms)
}

/// The fullest window with a known use; a tie goes to the weekly one.
fn fullest(windows: &[Window]) -> Option<&Window> {
    windows
        .iter()
        .fold(None, |best: Option<&Window>, w| match best {
            Some(b) if w.used < b.used || (w.used == b.used && w.kind != ChatWindow::Weekly) => {
                Some(b)
            }
            _ => Some(w),
        })
}

/// Decides what to spend now; see the module docs for the two rules.
pub fn plan(input: &Input<'_>) -> Plan {
    let mut skipped = Vec::new();
    if !input.settings.enabled {
        return Plan {
            action: None,
            skipped: vec![Skip::Disabled],
        };
    }
    if input.credits.available < 1 {
        return Plan {
            action: None,
            skipped: vec![Skip::NoCredits],
        };
    }
    let soonest = soonest_credit(input.credits, input.now_ms);
    let cooled_down = input
        .episodes
        .last_attempt_ms()
        .is_some_and(|at| input.now_ms.saturating_sub(at) < ATTEMPT_COOLDOWN_MS);

    if input.trigger == Trigger::Blocked {
        match plan_blocked(input, soonest, cooled_down) {
            Ok(action) => {
                return Plan {
                    action: Some(action),
                    skipped,
                };
            }
            Err(skip) => skipped.push(skip),
        }
    }
    match plan_salvage(input, soonest, cooled_down) {
        Ok(action) => Plan {
            action: Some(action),
            skipped,
        },
        Err(skip) => {
            skipped.push(skip);
            Plan {
                action: None,
                skipped,
            }
        }
    }
}

fn plan_blocked(
    input: &Input<'_>,
    soonest: Option<(&str, i64)>,
    cooled_down: bool,
) -> Result<Action, Skip> {
    let now = input.now_ms;
    let exhausted: Vec<&Window> = input
        .windows
        .iter()
        .filter(|w| w.used >= WINDOW_EXHAUSTED_MIN_FRACTION)
        .collect();
    let live = input.live_unblock_ms;
    let (unblock_ms, window) = if exhausted.is_empty() {
        // The windows look healthy but the 429 says otherwise: they predate the
        // block. Trust the provider's own deadline, placing the window by its scale.
        let live = live.ok_or(Skip::NoExhaustedWindow)?;
        if live - now > MAX_PLAUSIBLE_WEEKLY_REMAINING_MS {
            return Err(Skip::ResetImplausible);
        }
        let window =
            (live - now > MAX_PLAUSIBLE_PRIMARY_REMAINING_MS).then_some(ChatWindow::Weekly);
        (live, window)
    } else {
        // Blocked until every exhausted window rolls over: the latest reset. A
        // missing or implausible reset on any of them leaves the time unknown.
        let mut latest = i64::MIN;
        for w in &exhausted {
            let at = w.resets_at_ms.ok_or(Skip::NoResetTime)?;
            let plausible = match w.kind {
                ChatWindow::Weekly => MAX_PLAUSIBLE_WEEKLY_REMAINING_MS,
                ChatWindow::FiveHour => MAX_PLAUSIBLE_PRIMARY_REMAINING_MS,
            };
            if at - now > plausible {
                return Err(Skip::ResetImplausible);
            }
            latest = latest.max(at);
        }
        let mut window = exhausted
            .iter()
            .find(|w| w.kind == ChatWindow::Weekly)
            .or(exhausted.first())
            .map(|w| w.kind);
        let mut unblock = latest;
        // A plausible live deadline past every reset — by more than the rounding
        // slack, or further than a 5-hour window reaches — is a weekly block the
        // windows missed; the account stays blocked until then.
        if let Some(live) = live
            && live - now <= MAX_PLAUSIBLE_WEEKLY_REMAINING_MS
            && (live - now > MAX_PLAUSIBLE_PRIMARY_REMAINING_MS
                || live - latest > LIVE_HINT_TOLERANCE_MS)
        {
            window = Some(ChatWindow::Weekly);
            unblock = unblock.max(live);
        }
        (unblock, window)
    };
    let remaining = unblock_ms - now;
    if remaining < input.settings.min_blocked_ms {
        return Err(Skip::ResetTooSoon);
    }
    if input
        .credits
        .available
        .saturating_sub(input.settings.keep_credits)
        < 1
    {
        return Err(Skip::Reserve);
    }
    let key = blocked_key(input.provider, unblock_ms);
    check_episode(input, &key, false, cooled_down)?;
    Ok(Action {
        reason: Reason::Blocked,
        attempt_key: key,
        credit_id: soonest.map(|(id, _)| id.to_string()),
        expires_in_ms: soonest.map(|(_, at)| at - now),
        remaining_ms: Some(remaining),
        window,
    })
}

fn plan_salvage(
    input: &Input<'_>,
    soonest: Option<(&str, i64)>,
    cooled_down: bool,
) -> Result<Action, Skip> {
    let now = input.now_ms;
    let (id, expires_ms) = soonest.ok_or(Skip::NoExpiringCredit)?;
    let left = expires_ms - now;
    let imminent = left <= IMMINENT_EXPIRY_MS;
    if !imminent
        && !(input.settings.salvage_horizon_ms > 0 && left <= input.settings.salvage_horizon_ms)
    {
        return Err(Skip::NoExpiringCredit);
    }
    let window = fullest(input.windows);
    if !imminent && window.is_none_or(|w| w.used < SALVAGE_MIN_USED_FRACTION) {
        return Err(Skip::WindowMostlyFree);
    }
    let key = salvage_key(input.provider, expires_ms);
    check_episode(input, &key, imminent, cooled_down)?;
    Ok(Action {
        reason: Reason::Expiring,
        attempt_key: key,
        credit_id: Some(id.to_string()),
        expires_in_ms: Some(left),
        remaining_ms: None,
        window: window.map(|w| w.kind),
    })
}

/// The dedupe every spend goes through: tried already, parked, or too soon after the
/// last. A parked episode is retried at once when its credit is about to die.
fn check_episode(
    input: &Input<'_>,
    key: &str,
    ignore_deferral: bool,
    cooled_down: bool,
) -> Result<(), Skip> {
    if input.episodes.is_attempted(key) {
        return Err(Skip::AlreadyAttempted);
    }
    if !ignore_deferral
        && input
            .episodes
            .deferred_until(key)
            .is_some_and(|until| input.now_ms < until)
    {
        return Err(Skip::Deferred);
    }
    if cooled_down {
        return Err(Skip::Cooldown);
    }
    Ok(())
}

/// Whether a block on `model` can be lifted by a saved reset. The Spark models have a
/// usage meter of their own, and it is not known that a credit resets it, so a block
/// there is left alone (oh-my-pi does the same).
pub fn restores_model(model: &str) -> bool {
    !model.contains("-spark")
}

/// A consume outcome that settles its episode for good: the credit was spent, or can
/// never be. Anything else (`nothing_to_reset`, a flaky listing, an unknown code)
/// leaves the credit banked, so the episode is parked instead of buried.
pub fn is_terminal_outcome(code: &str) -> bool {
    matches!(code, "reset" | "already_redeemed" | "no_credit")
}
