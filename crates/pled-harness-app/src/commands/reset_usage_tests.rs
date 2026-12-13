use pled_harness_types::{
    Config, ModelRoute, Request, ResetCredit, ResetCredits, ResetRedeemed, SessionId, SessionMeta,
    ToastLevel,
};

use super::{credits_text, duration_text, nearest_expiry_text, redeemed_text};
use crate::action::Action;
use crate::commands::{CommandEffect, execute};
use crate::state::ClientState;

const NOW: i64 = 1_800_000_000;
const HOUR: i64 = 3600;

fn sent(effects: Vec<CommandEffect>) -> Vec<Request> {
    effects
        .into_iter()
        .filter_map(|e| match e {
            CommandEffect::Action(Action::Send(request)) => Some(request),
            _ => None,
        })
        .collect()
}

fn state_on(provider: &str) -> ClientState {
    let mut state: ClientState = ClientState::new(Config::default(), "0.1.0".into());
    state.meta = Some(SessionMeta::new(
        SessionId::new("s1"),
        "/p".into(),
        ModelRoute::new(provider, "gpt-5.1-codex"),
    ));
    state
}

fn list(available: u32, expiries_in: &[i64]) -> ResetCredits {
    ResetCredits {
        provider: "openai".into(),
        supported: true,
        available,
        credits: expiries_in
            .iter()
            .enumerate()
            .map(|(i, left)| ResetCredit {
                id: format!("c{i}"),
                expires_at: Some(NOW + left),
            })
            .collect(),
    }
}

#[test]
fn alone_the_command_asks_for_the_list_and_announces_it() {
    let mut state = state_on("openai");
    assert_eq!(
        sent(execute(&mut state, "/reset-usage")),
        [Request::ResetCredits {
            provider: "openai".into()
        }]
    );
    assert!(state.reset.announce);
}

#[test]
fn confirm_spends_one_and_a_stray_word_does_nothing() {
    let mut state = state_on("openai");
    assert_eq!(
        sent(execute(&mut state, "/reset-usage confirm")),
        [Request::RedeemResetCredit {
            provider: "openai".into()
        }]
    );
    assert!(!state.reset.announce, "a spend announces its own result");
    assert!(sent(execute(&mut state, "/reset-usage now")).is_empty());
    assert!(sent(execute(&mut state, "/reset-usage confirmed")).is_empty());
}

#[test]
fn without_a_model_there_is_no_provider_to_ask() {
    let mut state: ClientState = ClientState::new(Config::default(), "0.1.0".into());
    assert!(sent(execute(&mut state, "/reset-usage")).is_empty());
    assert!(!state.reset.announce);
}

#[test]
fn the_list_says_how_many_and_when_the_nearest_expires() {
    let (level, text) = credits_text(&list(3, &[30 * HOUR, 5 * HOUR + 20 * 60]), NOW);
    assert_eq!(level, ToastLevel::Info);
    assert!(text.contains("3"), "{text}");
    assert!(text.contains("expires in 5h 20m"), "{text}");
    assert!(text.contains("/reset-usage confirm"), "{text}");
}

#[test]
fn a_list_without_expiry_or_without_credits_or_support_says_so() {
    let mut undated = list(2, &[]);
    undated.credits = vec![ResetCredit {
        id: "a".into(),
        expires_at: None,
    }];
    let (_, text) = credits_text(&undated, NOW);
    assert!(text.contains("2") && !text.contains("expires"), "{text}");

    let (_, none) = credits_text(&list(0, &[]), NOW);
    assert!(none.contains("No saved usage resets"), "{none}");

    let (_, unsupported) = credits_text(&ResetCredits::unsupported("openrouter"), NOW);
    assert!(unsupported.contains("openrouter"), "{unsupported}");
}

#[test]
fn an_expired_credit_is_called_expired() {
    assert_eq!(
        nearest_expiry_text(&list(1, &[-60]), NOW).as_deref(),
        Some("has expired")
    );
    assert_eq!(nearest_expiry_text(&list(1, &[]), NOW), None);
}

#[test]
fn durations_read_in_the_two_largest_units() {
    assert_eq!(duration_text(0), "under a minute");
    assert_eq!(duration_text(59), "under a minute");
    assert_eq!(duration_text(45 * 60), "45m");
    assert_eq!(duration_text(3 * HOUR + 5 * 60), "3h 5m");
    assert_eq!(duration_text(50 * HOUR), "2d 2h");
    assert_eq!(duration_text(-10), "under a minute");
}

fn redeemed(ok: bool, code: &str, credits: Option<ResetCredits>) -> ResetRedeemed {
    ResetRedeemed {
        provider: "openai".into(),
        ok,
        code: code.into(),
        credits,
    }
}

#[test]
fn a_spend_is_a_success_and_shows_what_is_left() {
    let (level, text) = redeemed_text(&redeemed(true, "reset", Some(list(1, &[2 * HOUR]))), NOW);
    assert_eq!(level, ToastLevel::Success);
    assert!(text.contains("usage window is reset"), "{text}");
    assert!(text.contains("expires in 2h"), "{text}");
}

#[test]
fn every_refusal_is_a_warning_in_words() {
    for (code, needle) in [
        ("already_redeemed", "already spent"),
        ("no_credit", "no saved usage reset to spend"),
        ("nothing_to_reset", "Nothing to reset"),
        ("reset_in_progress", "being spent already"),
        ("unsupported", "has no saved usage resets"),
        ("http_502", "http_502"),
    ] {
        let (level, text) = redeemed_text(&redeemed(false, code, None), NOW);
        assert_eq!(level, ToastLevel::Warn, "{code}");
        assert!(text.contains(needle), "{code}: {text}");
    }
}
