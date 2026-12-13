//! The retry budget one request's attempts share — connection retries and
//! mid-stream reopens alike — and the waits it reports while it spends it.

use std::sync::Arc;
use std::time::Duration;

use futures::FutureExt;
use pled_harness_types::ProviderWait;

use crate::ProviderError;
use crate::governor::{GovernorPermit, ProviderGovernor};
use crate::retry::sleep_delay;
use crate::wait::WaitObserver;

pub struct RetryBudget {
    remaining: u32,
    pub(crate) used: u32,
    /// Told about every wait this request's attempts go through.
    observer: WaitObserver,
}

impl RetryBudget {
    pub fn new(max_retries: u32) -> Self {
        Self {
            remaining: max_retries,
            used: 0,
            observer: WaitObserver::default(),
        }
    }

    /// Report this request's waits (backoffs, queueing) to `observer`.
    pub fn observed(mut self, observer: WaitObserver) -> Self {
        self.observer = observer;
        self
    }

    /// Where this request's side-channel reports go.
    pub(crate) fn observer(&self) -> &WaitObserver {
        &self.observer
    }

    /// Sleep out `delay` before the retry just reserved, announcing it first.
    pub(crate) async fn back_off(&self, error: &ProviderError, delay: Duration) {
        if !delay.is_zero() {
            let max = self.used.saturating_add(self.remaining);
            self.observer.retrying(error, self.used, max, delay);
        }
        sleep_delay(delay).await;
    }

    /// Sleep out `delay` before the retry just reserved, clearing any cooldown
    /// started by this attempt if the backoff future is cancelled before wakeup.
    pub(crate) async fn back_off_for(
        &self,
        error: &ProviderError,
        delay: Duration,
        governor: &ProviderGovernor,
        cooldown_gen: Option<u64>,
    ) {
        let mut guard = CooldownGuard {
            governor,
            generation: cooldown_gen,
        };
        self.back_off(error, delay).await;
        guard.generation = None;
    }

    /// A slot on the account. A caller that has to queue for it says so; any
    /// wait reported before is cleared once the slot is held, right before the
    /// request goes out.
    pub(crate) async fn admit(
        &self,
        governor: &Arc<ProviderGovernor>,
        queued_bytes: u64,
    ) -> Result<GovernorPermit, ProviderError> {
        let mut acquire = std::pin::pin!(governor.acquire(queued_bytes));
        let result = match acquire.as_mut().now_or_never() {
            Some(result) => result,
            None => {
                self.observer.waiting(ProviderWait::Queued);
                acquire.await
            }
        };
        self.observer.resumed();
        result
    }

    pub(crate) fn reserve(&mut self) -> bool {
        if self.remaining == 0 {
            return false;
        }
        self.remaining -= 1;
        self.used = self.used.saturating_add(1);
        true
    }
}

impl Drop for RetryBudget {
    fn drop(&mut self) {
        self.observer.resumed();
    }
}

struct CooldownGuard<'a> {
    governor: &'a ProviderGovernor,
    generation: Option<u64>,
}

impl Drop for CooldownGuard<'_> {
    fn drop(&mut self) {
        if let Some(generation) = self.generation.take() {
            self.governor.clear_cooldown(generation);
        }
    }
}
