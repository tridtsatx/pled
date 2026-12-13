use pled_harness_types::{RateWindowInfo, ResetCredit, ResetCredits};

use super::*;

const NOW: i64 = 1_800_000_000_000;
const MIN: i64 = 60_000;
const HOUR: i64 = 3_600_000;

fn settings() -> Settings {
    Settings {
        enabled: true,
        min_blocked_ms: 60 * MIN,
        keep_credits: 0,
        salvage_horizon_ms: 12 * HOUR,
    }
}

/// Credits expiring `expiries_ms` from `NOW`.
fn credits(expiries_ms: &[i64]) -> ResetCredits {
    ResetCredits {
        provider: "openai".into(),
        supported: true,
        available: expiries_ms.len() as u32,
        credits: expiries_ms
            .iter()
            .enumerate()
            .map(|(i, left)| ResetCredit {
                id: format!("c{i}"),
                expires_at: Some((NOW + left) / 1000),
            })
            .collect(),
    }
}

fn window(kind: ChatWindow, used: f64, resets_in_ms: Option<i64>) -> Window {
    Window {
        kind,
        used,
        resets_at_ms: resets_in_ms.map(|left| NOW + left),
    }
}

struct Case {
    trigger: Trigger,
    settings: Settings,
    credits: ResetCredits,
    windows: Vec<Window>,
    live_unblock_in_ms: Option<i64>,
    episodes: Episodes,
}

impl Case {
    fn blocked(credits: ResetCredits) -> Self {
        Self {
            trigger: Trigger::Blocked,
            settings: settings(),
            credits,
            windows: Vec::new(),
            live_unblock_in_ms: None,
            episodes: Episodes::default(),
        }
    }

    fn sweep(credits: ResetCredits) -> Self {
        Self {
            trigger: Trigger::Sweep,
            ..Self::blocked(credits)
        }
    }

    fn plan(&self) -> Plan {
        plan(&Input {
            now_ms: NOW,
            trigger: self.trigger,
            provider: "openai",
            settings: self.settings,
            credits: &self.credits,
            windows: &self.windows,
            live_unblock_ms: self.live_unblock_in_ms.map(|left| NOW + left),
            episodes: &self.episodes,
        })
    }

    fn skip(&self) -> Skip {
        let plan = self.plan();
        assert_eq!(plan.action, None, "{plan:?}");
        *plan.skipped.first().expect("a skip reason")
    }

    fn action(&self) -> Action {
        self.plan().action.expect("an action")
    }
}

#[test]
fn the_settings_come_from_the_config_in_milliseconds() {
    let config = CodexConfig {
        auto_redeem: true,
        min_blocked_minutes: 90,
        keep_credits: 2,
        salvage_horizon_hours: 6,
    };
    assert_eq!(
        Settings::from(&config),
        Settings {
            enabled: true,
            min_blocked_ms: 90 * MIN,
            keep_credits: 2,
            salvage_horizon_ms: 6 * HOUR,
        }
    );
    assert!(!Settings::from(&CodexConfig::default()).enabled);
}

#[test]
fn nothing_is_spent_while_auto_redeem_is_off() {
    let mut case = Case::blocked(credits(&[HOUR]));
    case.settings.enabled = false;
    case.live_unblock_in_ms = Some(4 * HOUR);
    assert_eq!(case.skip(), Skip::Disabled);
}

#[test]
fn no_credits_means_nothing_to_spend() {
    let mut case = Case::blocked(credits(&[]));
    case.live_unblock_in_ms = Some(4 * HOUR);
    assert_eq!(case.skip(), Skip::NoCredits);
}

// ---- blocked -------------------------------------------------------------------

#[test]
fn an_exhausted_window_that_stays_long_enough_is_restored() {
    let mut case = Case::blocked(credits(&[40 * HOUR, 30 * HOUR]));
    case.windows = vec![window(ChatWindow::FiveHour, 1.0, Some(3 * HOUR))];
    let action = case.action();
    assert_eq!(action.reason, Reason::Blocked);
    assert_eq!(action.remaining_ms, Some(3 * HOUR));
    assert_eq!(action.window, Some(ChatWindow::FiveHour));
    // The credit that dies soonest goes first.
    assert_eq!(action.credit_id.as_deref(), Some("c1"));
    assert_eq!(action.expires_in_ms, Some(30 * HOUR));
}

#[test]
fn a_block_shorter_than_the_minimum_is_waited_out() {
    let mut case = Case::blocked(credits(&[40 * HOUR]));
    case.windows = vec![window(ChatWindow::FiveHour, 1.0, Some(59 * MIN))];
    assert_eq!(case.skip(), Skip::ResetTooSoon);
    case.windows = vec![window(ChatWindow::FiveHour, 1.0, Some(60 * MIN))];
    assert_eq!(case.action().reason, Reason::Blocked);
    // A zero minimum spends on any wait.
    case.settings.min_blocked_ms = 0;
    case.windows = vec![window(ChatWindow::FiveHour, 1.0, Some(MIN))];
    assert_eq!(case.action().reason, Reason::Blocked);
}

#[test]
fn the_block_lasts_until_the_latest_exhausted_window() {
    let mut case = Case::blocked(credits(&[40 * HOUR]));
    case.windows = vec![
        window(ChatWindow::FiveHour, 1.0, Some(30 * MIN)),
        window(ChatWindow::Weekly, 1.0, Some(50 * HOUR)),
    ];
    let action = case.action();
    assert_eq!(action.remaining_ms, Some(50 * HOUR));
    assert_eq!(action.window, Some(ChatWindow::Weekly));
}

#[test]
fn only_the_exhausted_window_counts() {
    // The weekly window is far from spent: its distant reset is no reason to wait.
    let mut case = Case::blocked(credits(&[40 * HOUR]));
    case.windows = vec![
        window(ChatWindow::FiveHour, 1.0, Some(2 * HOUR)),
        window(ChatWindow::Weekly, 0.3, Some(100 * HOUR)),
    ];
    assert_eq!(case.action().remaining_ms, Some(2 * HOUR));
}

#[test]
fn an_exhausted_window_without_a_usable_reset_is_not_restored() {
    let mut case = Case::blocked(credits(&[40 * HOUR]));
    case.windows = vec![window(ChatWindow::FiveHour, 1.0, None)];
    assert_eq!(case.skip(), Skip::NoResetTime);
    // A 5-hour reset more than six hours out cannot be right.
    case.windows = vec![window(ChatWindow::FiveHour, 1.0, Some(7 * HOUR))];
    assert_eq!(case.skip(), Skip::ResetImplausible);
    case.windows = vec![window(ChatWindow::Weekly, 1.0, Some(8 * 24 * HOUR))];
    assert_eq!(case.skip(), Skip::ResetImplausible);
}

#[test]
fn healthy_windows_yield_to_the_429s_own_deadline() {
    let mut case = Case::blocked(credits(&[40 * HOUR]));
    case.windows = vec![window(ChatWindow::FiveHour, 0.2, Some(HOUR))];
    // No deadline and no exhausted window: nothing says what blocked the turn.
    assert_eq!(case.skip(), Skip::NoExhaustedWindow);

    case.live_unblock_in_ms = Some(2 * HOUR);
    let action = case.action();
    assert_eq!(action.remaining_ms, Some(2 * HOUR));
    assert_eq!(action.window, None, "a wait that short fits either window");

    case.live_unblock_in_ms = Some(3 * 24 * HOUR);
    let action = case.action();
    assert_eq!(action.window, Some(ChatWindow::Weekly));

    case.live_unblock_in_ms = Some(8 * 24 * HOUR);
    assert_eq!(case.skip(), Skip::ResetImplausible);
}

#[test]
fn a_deadline_far_past_the_reported_reset_is_a_weekly_block() {
    let mut case = Case::blocked(credits(&[40 * HOUR]));
    case.windows = vec![window(ChatWindow::FiveHour, 1.0, Some(2 * HOUR))];
    // Within the rounding slack of the 5-hour reset: that window it is.
    case.live_unblock_in_ms = Some(2 * HOUR + 4 * MIN);
    assert_eq!(case.action().window, Some(ChatWindow::FiveHour));
    // Hours later than any 5-hour reset: the weekly window blocks, and the wait is longer.
    case.live_unblock_in_ms = Some(30 * HOUR);
    let action = case.action();
    assert_eq!(action.window, Some(ChatWindow::Weekly));
    assert_eq!(action.remaining_ms, Some(30 * HOUR));
}

#[test]
fn the_reserve_is_kept_for_blocked_spends() {
    let mut case = Case::blocked(credits(&[40 * HOUR]));
    case.windows = vec![window(ChatWindow::FiveHour, 1.0, Some(3 * HOUR))];
    case.settings.keep_credits = 1;
    assert_eq!(case.skip(), Skip::Reserve);

    case.credits = credits(&[40 * HOUR, 41 * HOUR]);
    assert_eq!(case.action().reason, Reason::Blocked);
    case.settings.keep_credits = 2;
    assert_eq!(case.skip(), Skip::Reserve);
}

#[test]
fn a_sweep_never_restores() {
    let mut case = Case::sweep(credits(&[40 * HOUR]));
    case.windows = vec![window(ChatWindow::FiveHour, 1.0, Some(4 * HOUR))];
    case.live_unblock_in_ms = Some(4 * HOUR);
    assert_eq!(case.skip(), Skip::NoExpiringCredit);
}

// ---- salvage -------------------------------------------------------------------

#[test]
fn a_credit_about_to_expire_is_spent_when_the_window_is_used() {
    let mut case = Case::sweep(credits(&[30 * HOUR, 6 * HOUR]));
    case.windows = vec![window(ChatWindow::Weekly, 0.5, Some(40 * HOUR))];
    let action = case.action();
    assert_eq!(action.reason, Reason::Expiring);
    assert_eq!(action.credit_id.as_deref(), Some("c1"));
    assert_eq!(action.expires_in_ms, Some(6 * HOUR));
    assert_eq!(action.window, Some(ChatWindow::Weekly));
}

#[test]
fn salvage_waits_for_the_horizon_and_for_use() {
    let mut case = Case::sweep(credits(&[13 * HOUR]));
    case.windows = vec![window(ChatWindow::FiveHour, 0.9, Some(HOUR))];
    assert_eq!(case.skip(), Skip::NoExpiringCredit, "outside the horizon");

    case.credits = credits(&[12 * HOUR]);
    assert_eq!(case.action().reason, Reason::Expiring);

    // A mostly free window restores too little to spend a credit on.
    case.windows = vec![window(ChatWindow::FiveHour, 0.24, Some(HOUR))];
    assert_eq!(case.skip(), Skip::WindowMostlyFree);
    case.windows = vec![window(ChatWindow::FiveHour, 0.25, Some(HOUR))];
    assert_eq!(case.action().reason, Reason::Expiring);

    // Unknown use is not a reason to spend either.
    case.windows = Vec::new();
    assert_eq!(case.skip(), Skip::WindowMostlyFree);
}

#[test]
fn either_window_is_enough_for_salvage() {
    let mut case = Case::sweep(credits(&[3 * HOUR]));
    case.windows = vec![
        window(ChatWindow::FiveHour, 0.0, Some(HOUR)),
        window(ChatWindow::Weekly, 0.6, Some(40 * HOUR)),
    ];
    assert_eq!(case.action().window, Some(ChatWindow::Weekly));
    // A tie is reported as the weekly window.
    case.windows = vec![
        window(ChatWindow::FiveHour, 0.5, Some(HOUR)),
        window(ChatWindow::Weekly, 0.5, Some(40 * HOUR)),
    ];
    assert_eq!(case.action().window, Some(ChatWindow::Weekly));
}

#[test]
fn a_zero_horizon_leaves_only_the_last_chance() {
    let mut case = Case::sweep(credits(&[2 * HOUR]));
    case.settings.salvage_horizon_ms = 0;
    case.windows = vec![window(ChatWindow::FiveHour, 0.9, Some(HOUR))];
    assert_eq!(case.skip(), Skip::NoExpiringCredit);

    // Inside five minutes it is spent whatever the use, or the horizon.
    case.credits = credits(&[4 * MIN]);
    case.windows = Vec::new();
    let action = case.action();
    assert_eq!(action.reason, Reason::Expiring);
    assert_eq!(action.expires_in_ms, Some(4 * MIN));
}

#[test]
fn the_reserve_does_not_hold_back_a_credit_that_is_about_to_die() {
    let mut case = Case::sweep(credits(&[3 * HOUR]));
    case.settings.keep_credits = 5;
    case.windows = vec![window(ChatWindow::FiveHour, 0.9, Some(HOUR))];
    assert_eq!(case.action().reason, Reason::Expiring);
}

#[test]
fn expired_and_undated_credits_are_not_salvaged() {
    let mut case = Case::sweep(credits(&[-HOUR]));
    case.windows = vec![window(ChatWindow::FiveHour, 0.9, Some(HOUR))];
    assert_eq!(case.skip(), Skip::NoExpiringCredit);

    case.credits.credits = vec![ResetCredit {
        id: "undated".into(),
        expires_at: None,
    }];
    assert_eq!(case.skip(), Skip::NoExpiringCredit);

    // Among live credits the soonest decides, whatever the list order.
    case.credits = credits(&[9 * HOUR, 2 * HOUR, 5 * HOUR]);
    assert_eq!(case.action().credit_id.as_deref(), Some("c1"));
}

#[test]
fn a_blocked_turn_falls_back_to_salvage_when_the_wait_is_short() {
    // The wait is too short to restore, but the credit is about to expire anyway.
    let mut case = Case::blocked(credits(&[2 * HOUR]));
    case.windows = vec![window(ChatWindow::FiveHour, 1.0, Some(10 * MIN))];
    let plan = case.plan();
    assert_eq!(plan.skipped, vec![Skip::ResetTooSoon]);
    assert_eq!(plan.action.expect("salvage").reason, Reason::Expiring);
}

// ---- episodes ------------------------------------------------------------------

#[test]
fn an_episode_is_tried_once() {
    let mut case = Case::blocked(credits(&[40 * HOUR]));
    case.windows = vec![window(ChatWindow::FiveHour, 1.0, Some(3 * HOUR))];
    let key = case.action().attempt_key;
    case.episodes.record_attempt(&key, NOW - 10 * MIN);
    assert_eq!(case.skip(), Skip::AlreadyAttempted);
}

#[test]
fn a_key_survives_the_jitter_of_a_reset_time() {
    let mut case = Case::blocked(credits(&[40 * HOUR]));
    case.windows = vec![window(ChatWindow::FiveHour, 1.0, Some(3 * HOUR))];
    let first = case.action().attempt_key;
    case.windows = vec![window(ChatWindow::FiveHour, 1.0, Some(3 * HOUR + 7_000))];
    assert_eq!(case.action().attempt_key, first);
    case.windows = vec![window(ChatWindow::FiveHour, 1.0, Some(3 * HOUR + 2 * MIN))];
    assert_ne!(case.action().attempt_key, first);
}

#[test]
fn a_parked_episode_waits_unless_the_credit_is_about_to_die() {
    let mut case = Case::sweep(credits(&[3 * HOUR]));
    case.windows = vec![window(ChatWindow::FiveHour, 0.9, Some(HOUR))];
    let key = case.action().attempt_key;
    case.episodes.record_attempt(&key, NOW - 40 * MIN);
    case.episodes.defer(&key, NOW - 10 * MIN);
    assert!(
        !case.episodes.is_attempted(&key),
        "a deferral frees the key"
    );
    assert_eq!(case.skip(), Skip::Deferred);

    // Thirty minutes after the refusal it is tried again.
    case.episodes.defer(&key, NOW - 31 * MIN);
    assert_eq!(case.action().reason, Reason::Expiring);

    // Inside the last five minutes a deferral no longer counts.
    let mut last = Case::sweep(credits(&[3 * MIN]));
    let key = last.action().attempt_key;
    last.episodes.defer(&key, NOW);
    assert_eq!(last.action().reason, Reason::Expiring);
}

#[test]
fn attempts_close_together_are_one_attempt() {
    let mut case = Case::sweep(credits(&[3 * MIN]));
    case.episodes.record_attempt("other-episode", NOW - 30_000);
    assert_eq!(case.skip(), Skip::Cooldown);
    case.episodes.record_attempt("other-episode", NOW - 61_000);
    assert_eq!(case.action().reason, Reason::Expiring);
}

#[test]
fn the_ledger_forgets_its_oldest_episodes() {
    let mut episodes = Episodes::default();
    for i in 0..200 {
        episodes.record_attempt(&format!("k{i}"), i);
        episodes.defer(&format!("d{i}"), i);
    }
    assert!(episodes.attempted.len() <= LEDGER_CAP);
    assert!(episodes.deferred.len() <= LEDGER_CAP);
    assert!(episodes.is_attempted("k199"));
    assert!(!episodes.is_attempted("k0"));
}

#[test]
fn only_a_spent_or_impossible_credit_settles_an_episode() {
    for code in ["reset", "already_redeemed", "no_credit"] {
        assert!(is_terminal_outcome(code), "{code}");
    }
    for code in ["nothing_to_reset", "http_500", "something_new", ""] {
        assert!(!is_terminal_outcome(code), "{code}");
    }
}

// ---- windows -------------------------------------------------------------------

fn info(id: &str, utilization: f64, resets_at: Option<i64>) -> RateWindowInfo {
    RateWindowInfo {
        id: id.into(),
        utilization,
        resets_at,
    }
}

#[test]
fn windows_are_told_apart_by_label_then_by_slot() {
    let windows = chat_windows(&[info("5h", 0.4, Some(100)), info("7d", 0.9, None)]);
    assert_eq!(windows[0].kind, ChatWindow::FiveHour);
    assert_eq!(windows[0].resets_at_ms, Some(100_000));
    assert_eq!(windows[1].kind, ChatWindow::Weekly);

    let by_slot = chat_windows(&[info("90m", 0.4, None), info("30d", 0.1, None)]);
    assert_eq!(by_slot[0].kind, ChatWindow::FiveHour);
    assert_eq!(by_slot[1].kind, ChatWindow::Weekly);

    let named = chat_windows(&[info("secondary", 0.4, None)]);
    assert_eq!(named[0].kind, ChatWindow::Weekly);
}

#[test]
fn unusable_utilisation_is_dropped_or_clamped() {
    let windows = chat_windows(&[info("5h", f64::NAN, None), info("7d", 3.0, None)]);
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].used, 1.0);
}

#[test]
fn a_spark_model_has_a_meter_a_credit_may_not_reset() {
    assert!(restores_model("gpt-5.1-codex"));
    assert!(restores_model("gpt-5.5"));
    assert!(!restores_model("gpt-5.3-codex-spark"));
}
