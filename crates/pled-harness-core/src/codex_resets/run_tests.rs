use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use pled_harness_provider::{CompletionRequest, EventStream, Provider, ProviderError};
use pled_harness_types::{
    ModelInfo, ModelRoute, RateWindowInfo, ResetCredit, ResetCredits, ResetRedeemed,
};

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

/// A ChatGPT plan with scripted credits and answers.
struct Fake {
    supported: bool,
    list: Mutex<ResetCredits>,
    /// What a redeem answers: `(ok, code)`; `None` makes it a transport error.
    redeem: Mutex<Option<(bool, &'static str)>>,
    list_calls: AtomicUsize,
    redeem_calls: Mutex<Vec<Option<String>>>,
}

impl Fake {
    fn new(list: ResetCredits) -> Self {
        Self {
            supported: true,
            list: Mutex::new(list),
            redeem: Mutex::new(Some((true, "reset"))),
            list_calls: AtomicUsize::new(0),
            redeem_calls: Mutex::new(Vec::new()),
        }
    }

    fn answering(self, answer: Option<(bool, &'static str)>) -> Self {
        *self.redeem.lock().unwrap() = answer;
        self
    }

    fn lists(&self) -> usize {
        self.list_calls.load(Ordering::SeqCst)
    }

    fn redeems(&self) -> Vec<Option<String>> {
        self.redeem_calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl Provider for Fake {
    fn id(&self) -> &str {
        "openai"
    }

    fn has_reset_credits(&self) -> bool {
        self.supported
    }

    async fn reset_credits(&self) -> Result<Option<ResetCredits>, ProviderError> {
        self.list_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.supported.then(|| self.list.lock().unwrap().clone()))
    }

    async fn redeem_reset_credit(
        &self,
        credit_id: Option<&str>,
    ) -> Result<Option<ResetRedeemed>, ProviderError> {
        if !self.supported {
            return Ok(None);
        }
        self.redeem_calls
            .lock()
            .unwrap()
            .push(credit_id.map(str::to_string));
        let Some((ok, code)) = *self.redeem.lock().unwrap() else {
            return Err(ProviderError::Transport("connection reset".into()));
        };
        if ok {
            let mut list = self.list.lock().unwrap();
            if !list.credits.is_empty() {
                list.credits.remove(0);
                list.available -= 1;
            }
        }
        Ok(Some(ResetRedeemed {
            provider: "openai".into(),
            ok,
            code: code.into(),
            credits: None,
        }))
    }

    async fn complete(&self, _request: CompletionRequest) -> Result<EventStream, ProviderError> {
        Err(ProviderError::Config("not a model".into()))
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(Vec::new())
    }

    fn model_info(&self, _model: &str) -> ModelInfo {
        ModelInfo {
            route: ModelRoute::new("openai", "m"),
            ..ModelInfo::default()
        }
    }
}

fn window(id: &str, used: f64, resets_in_ms: i64) -> RateWindowInfo {
    RateWindowInfo {
        id: id.into(),
        utilization: used,
        resets_at: Some((NOW + resets_in_ms) / 1000),
    }
}

fn resets_at(left_ms: i64) -> Option<i64> {
    Some((NOW + left_ms) / 1000)
}

#[tokio::test]
async fn a_block_spends_the_soonest_credit_and_says_so() {
    let coordinator = Coordinator::default();
    let fake = Fake::new(credits(&[40 * HOUR, 30 * HOUR]));
    coordinator.note_windows("openai", &[window("5h", 1.0, 3 * HOUR)], NOW);
    let notices = Mutex::new(Vec::new());
    let notify = |text: String| notices.lock().unwrap().push(text);

    let lifted = recover_blocked(
        &coordinator,
        &fake,
        settings(),
        resets_at(3 * HOUR),
        NOW,
        &notify,
    )
    .await;

    assert!(lifted);
    assert_eq!(fake.redeems(), vec![Some("c1".to_string())]);
    let notices = notices.lock().unwrap();
    assert_eq!(notices.len(), 1);
    assert!(
        notices[0].contains("would have blocked this turn for 3h"),
        "{}",
        notices[0]
    );
}

#[tokio::test]
async fn nothing_is_read_or_spent_while_the_setting_is_off_or_the_plan_has_no_credits() {
    let coordinator = Coordinator::default();
    let notify = |_: String| {};

    let fake = Fake::new(credits(&[HOUR]));
    let off = Settings {
        enabled: false,
        ..settings()
    };
    assert!(!recover_blocked(&coordinator, &fake, off, resets_at(4 * HOUR), NOW, &notify).await);
    sweep(&coordinator, &fake, off, NOW, &notify).await;

    let mut api_key = Fake::new(credits(&[HOUR]));
    api_key.supported = false;
    assert!(
        !recover_blocked(
            &coordinator,
            &api_key,
            settings(),
            resets_at(4 * HOUR),
            NOW,
            &notify
        )
        .await
    );
    sweep(&coordinator, &api_key, settings(), NOW, &notify).await;

    assert_eq!(fake.lists() + api_key.lists(), 0);
    assert!(fake.redeems().is_empty() && api_key.redeems().is_empty());
}

#[tokio::test]
async fn a_block_is_read_live_not_from_the_cache() {
    let coordinator = Coordinator::default();
    let fake = Fake::new(credits(&[40 * HOUR]));
    let notify = |_: String| {};
    // A cached list from before the 429 says there is nothing to spend.
    coordinator.store_credits("openai", NOW, credits(&[]));
    coordinator.note_windows("openai", &[window("5h", 1.0, 3 * HOUR)], NOW);
    assert!(
        recover_blocked(
            &coordinator,
            &fake,
            settings(),
            resets_at(3 * HOUR),
            NOW,
            &notify
        )
        .await
    );
    assert_eq!(fake.lists(), 1);
}

#[tokio::test]
async fn a_block_is_spent_once_per_episode() {
    let coordinator = Coordinator::default();
    let fake = Fake::new(credits(&[40 * HOUR, 41 * HOUR]));
    let notify = |_: String| {};
    coordinator.note_windows("openai", &[window("5h", 1.0, 3 * HOUR)], NOW);

    let first = recover_blocked(
        &coordinator,
        &fake,
        settings(),
        resets_at(3 * HOUR),
        NOW,
        &notify,
    );
    assert!(first.await);
    // The same block, again (a second request got the 429 too): no second credit.
    let later = NOW + 2 * MIN;
    let second = recover_blocked(
        &coordinator,
        &fake,
        settings(),
        resets_at(3 * HOUR),
        later,
        &notify,
    );
    assert!(!second.await);
    assert_eq!(fake.redeems().len(), 1);
}

#[tokio::test]
async fn a_refusal_that_keeps_the_credit_parks_the_episode_for_half_an_hour() {
    let coordinator = Coordinator::default();
    let fake = Fake::new(credits(&[40 * HOUR])).answering(Some((false, "nothing_to_reset")));
    let notices = Mutex::new(Vec::new());
    let notify = |text: String| notices.lock().unwrap().push(text);
    let block = resets_at(3 * HOUR);
    coordinator.note_windows("openai", &[window("5h", 1.0, 3 * HOUR)], NOW);

    assert!(!recover_blocked(&coordinator, &fake, settings(), block, NOW, &notify).await);
    assert!(
        notices.lock().unwrap().is_empty(),
        "a refusal is not announced"
    );

    let soon = NOW + 5 * MIN;
    assert!(!recover_blocked(&coordinator, &fake, settings(), block, soon, &notify).await);
    assert_eq!(fake.redeems().len(), 1, "parked");

    // Half an hour on, the backend may agree; the windows are stale by now, so the
    // 429's own deadline carries the decision.
    *fake.redeem.lock().unwrap() = Some((true, "reset"));
    let after = NOW + 31 * MIN;
    assert!(recover_blocked(&coordinator, &fake, settings(), block, after, &notify).await);
    assert_eq!(fake.redeems().len(), 2);
}

#[tokio::test]
async fn a_transport_failure_is_not_a_reset_and_not_a_panic() {
    let coordinator = Coordinator::default();
    let fake = Fake::new(credits(&[40 * HOUR])).answering(None);
    let notify = |_: String| {};
    coordinator.note_windows("openai", &[window("5h", 1.0, 3 * HOUR)], NOW);
    assert!(
        !recover_blocked(
            &coordinator,
            &fake,
            settings(),
            resets_at(3 * HOUR),
            NOW,
            &notify
        )
        .await
    );
    assert_eq!(fake.redeems().len(), 1);
}

#[tokio::test]
async fn a_spend_in_flight_is_not_doubled() {
    let coordinator = Coordinator::default();
    let fake = Fake::new(credits(&[40 * HOUR]));
    let notify = |_: String| {};
    coordinator.note_windows("openai", &[window("5h", 1.0, 3 * HOUR)], NOW);
    let busy = coordinator.begin_redeem("openai").expect("free");
    assert!(
        !recover_blocked(
            &coordinator,
            &fake,
            settings(),
            resets_at(3 * HOUR),
            NOW,
            &notify
        )
        .await
    );
    assert!(fake.redeems().is_empty());
    drop(busy);
    assert!(
        recover_blocked(
            &coordinator,
            &fake,
            settings(),
            resets_at(3 * HOUR),
            NOW,
            &notify
        )
        .await
    );
}

#[tokio::test]
async fn a_sweep_spends_a_credit_about_to_expire() {
    let coordinator = Coordinator::default();
    let fake = Fake::new(credits(&[3 * HOUR]));
    let notices = Mutex::new(Vec::new());
    let notify = |text: String| notices.lock().unwrap().push(text);
    coordinator.note_windows("openai", &[window("7d", 0.6, 50 * HOUR)], NOW);

    sweep(&coordinator, &fake, settings(), NOW, &notify).await;

    assert_eq!(fake.redeems(), vec![Some("c0".to_string())]);
    let notices = notices.lock().unwrap();
    assert!(
        notices[0].contains("would have expired in 3h"),
        "{}",
        notices[0]
    );
}

#[tokio::test]
async fn a_sweep_reads_the_list_once_while_the_cache_is_fresh() {
    let coordinator = Coordinator::default();
    let fake = Fake::new(credits(&[40 * HOUR]));
    let notify = |_: String| {};
    sweep(&coordinator, &fake, settings(), NOW, &notify).await;
    sweep(&coordinator, &fake, settings(), NOW + 4 * MIN, &notify).await;
    assert_eq!(fake.lists(), 1);
    sweep(&coordinator, &fake, settings(), NOW + 6 * MIN, &notify).await;
    assert_eq!(fake.lists(), 2, "the copy expired");
    assert!(fake.redeems().is_empty());
}

#[tokio::test]
async fn a_sweep_in_the_last_minutes_needs_no_usage_and_ignores_the_reserve() {
    let coordinator = Coordinator::default();
    let fake = Fake::new(credits(&[4 * MIN]));
    let notify = |_: String| {};
    let reserve = Settings {
        keep_credits: 3,
        salvage_horizon_ms: 0,
        ..settings()
    };
    sweep(&coordinator, &fake, reserve, NOW, &notify).await;
    assert_eq!(fake.redeems().len(), 1);
}

#[tokio::test]
async fn the_list_is_live_and_says_when_a_provider_has_none() {
    let coordinator = Coordinator::default();
    let fake = Fake::new(credits(&[HOUR]));
    coordinator.store_credits("openai", NOW, credits(&[]));
    let got = list(&coordinator, &fake, NOW).await.unwrap();
    assert_eq!(got.available, 1);

    let mut api_key = Fake::new(credits(&[HOUR]));
    api_key.supported = false;
    let got = list(&coordinator, &api_key, NOW).await.unwrap();
    assert!(!got.supported);
    assert_eq!(got.provider, "openai");
}

#[tokio::test]
async fn a_manual_redeem_takes_the_soonest_credit_and_returns_the_new_list() {
    let coordinator = Coordinator::default();
    let fake = Fake::new(credits(&[HOUR, 2 * HOUR]));
    let got = redeem(&coordinator, &fake, NOW).await.unwrap();
    assert!(got.ok);
    assert_eq!(got.code, "reset");
    assert_eq!(got.credits.expect("the list after").available, 1);
    assert_eq!(fake.redeems(), vec![None], "the provider picks the soonest");
}

#[tokio::test]
async fn a_manual_redeem_reports_refusals_and_busy_accounts_by_code() {
    let coordinator = Coordinator::default();
    let fake = Fake::new(credits(&[HOUR])).answering(Some((false, "no_credit")));
    let got = redeem(&coordinator, &fake, NOW).await.unwrap();
    assert!(!got.ok);
    assert_eq!(got.code, "no_credit");

    let busy = coordinator.begin_redeem("openai").expect("free");
    let got = redeem(&coordinator, &fake, NOW).await.unwrap();
    assert_eq!(got.code, CODE_IN_PROGRESS);
    drop(busy);

    let mut api_key = Fake::new(credits(&[]));
    api_key.supported = false;
    let got = redeem(&coordinator, &api_key, NOW).await.unwrap();
    assert_eq!(got.code, CODE_UNSUPPORTED);

    let broken = Fake::new(credits(&[HOUR])).answering(None);
    assert!(redeem(&coordinator, &broken, NOW).await.is_err());
}

#[test]
fn a_spend_is_described_in_plain_time() {
    assert_eq!(duration(0), "under a minute");
    assert_eq!(duration(45 * MIN), "45m");
    assert_eq!(duration(3 * HOUR), "3h");
    assert_eq!(duration(3 * HOUR + 20 * MIN), "3h 20m");
    assert_eq!(duration(50 * HOUR), "2d 2h");
    assert_eq!(duration(-5), "under a minute");
}
